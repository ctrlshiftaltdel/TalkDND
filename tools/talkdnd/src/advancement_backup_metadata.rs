//! Metadata captured before a D backup reads the source tree.
//!
//! The same per-entry record is reused twice. `restore_and_verify_copy`
//! installs it on the backup copy; [`Inventory::apply_to_staged`] installs it
//! on the exclusive temp file a publish or explicit recovery renames over an
//! existing target. Both verify mode, owner/group, ACL/xattr and the
//! recoverable atime/mtime by re-reading the entry before the rename. The
//! POSIX status-change timestamp (`ctime`) is captured for audit only: a
//! rename or any metadata write changes it, so it is never compared or
//! claimed as restored. Linux creation time is not available, so no
//! creation-time claim is made either (macOS keeps its own birth-time check).
//!
//! This module owns no `unsafe`: every ACL/xattr/owner system call lives in
//! the private [`platform`] adapter, which exposes safe signatures and keeps
//! each `SAFETY:` note next to the operation it justifies.

use std::fs::{self, File, FileTimes, Metadata};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use anyhow::bail;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::advancement_commit::{is_root_excluded, posix_rel, BACKUP_MANIFEST};

mod platform;

#[derive(Deserialize, Serialize)]
pub(crate) struct Inventory {
    attribute_inspection: AttributeInspection,
    entries: Vec<Entry>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum AttributeInspection {
    LinuxProcessVisible,
    LinuxExt4,
    DarwinAclAndXattr,
}

#[derive(Deserialize, PartialEq, Eq, Serialize)]
struct Attribute {
    name: Vec<u8>,
    value: Vec<u8>,
}

#[derive(Deserialize, Serialize)]
struct Entry {
    path: String,
    directory: bool,
    accessed: Timestamp,
    modified: Timestamp,
    birth_time: Option<Timestamp>,
    posix: Posix,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attributes: Vec<Attribute>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Timestamp {
    seconds: i64,
    nanoseconds: u32,
}

impl Timestamp {
    fn from_system_time(value: SystemTime) -> Result<Self> {
        let nanos = match value.duration_since(UNIX_EPOCH) {
            Ok(duration) => i128::try_from(duration.as_nanos())?,
            Err(error) => -i128::try_from(error.duration().as_nanos())?,
        };
        Ok(Self {
            seconds: i64::try_from(nanos.div_euclid(1_000_000_000))?,
            nanoseconds: u32::try_from(nanos.rem_euclid(1_000_000_000))?,
        })
    }

    fn system_time(self) -> Result<SystemTime> {
        let seconds = Duration::from_secs(self.seconds.unsigned_abs());
        let whole = if self.seconds.is_negative() {
            UNIX_EPOCH.checked_sub(seconds)
        } else {
            UNIX_EPOCH.checked_add(seconds)
        };
        whole
            .and_then(|time| time.checked_add(Duration::from_nanos(u64::from(self.nanoseconds))))
            .context("backup timestamp is outside the supported range")
    }
}

#[derive(Deserialize, PartialEq, Eq, Serialize)]
struct Posix {
    mode: u32,
    uid: u32,
    gid: u32,
    ctime: Timestamp,
    #[serde(skip)]
    device: u64,
    #[serde(skip)]
    inode: u64,
}

impl Posix {
    #[cfg(unix)]
    fn read(metadata: &Metadata) -> Result<Self> {
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            mode: metadata.mode() & 0o7777,
            uid: metadata.uid(),
            gid: metadata.gid(),
            ctime: Timestamp {
                seconds: metadata.ctime(),
                nanoseconds: u32::try_from(metadata.ctime_nsec())?,
            },
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }

    #[cfg(not(unix))]
    fn read(_metadata: &Metadata) -> Result<Self> {
        bail!("this platform has no verified backup metadata implementation")
    }
}

impl Entry {
    fn read(root: &Path, path: &Path, inspection: AttributeInspection) -> Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        ensure!(
            metadata.is_file() || metadata.is_dir(),
            "备份元数据检查拒绝符号链接或特殊文件"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                !metadata.is_file() || metadata.nlink() == 1,
                "无法安全复制硬链接"
            );
        }
        let attributes = if inspection == AttributeInspection::LinuxExt4 {
            platform::read_ext4_attributes(path)?
        } else {
            platform::inspect_attributes(path, &metadata)?;
            Vec::new()
        };
        let birth_time = match metadata.created() {
            Ok(value) => Some(Timestamp::from_system_time(value)?),
            Err(error) if error.kind() == std::io::ErrorKind::Unsupported => None,
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            path: posix_rel(root, path)?,
            directory: metadata.is_dir(),
            accessed: Timestamp::from_system_time(metadata.accessed()?)?,
            modified: Timestamp::from_system_time(metadata.modified()?)?,
            birth_time,
            posix: Posix::read(&metadata)?,
            attributes,
        })
    }

    fn restore_copy(&self, path: &Path, inspection: AttributeInspection) -> Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        let before = Self::read(path, path, inspection)?;
        ensure!(before.directory == self.directory, "备份文件类型不匹配");
        let file = open_copy(path)?;
        if before.posix.uid != self.posix.uid || before.posix.gid != self.posix.gid {
            ensure!(
                inspection == AttributeInspection::LinuxExt4,
                "无法保留备份所有者或组"
            );
            platform::set_ext4_owner(&file, self.posix.uid, self.posix.gid)?;
        }
        if inspection == AttributeInspection::LinuxExt4 {
            // Install the actual POSIX ACL first. The staged file is still
            // mode 0600 here, and chmod derives its group bits from the ACL
            // mask; setting the mode before the ACL could transiently expose
            // the staged bytes to the owning group when the original ACL
            // excludes it. Running chmod afterwards reconciles the ACL mask
            // to the already verified original mode.
            platform::set_ext4_attributes(
                &file,
                &platform::read_ext4_attributes(path)?,
                &self.attributes,
            )?;
        }
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(self.posix.mode))?;
        let times = FileTimes::new()
            .set_accessed(self.accessed.system_time()?)
            .set_modified(self.modified.system_time()?);
        #[cfg(target_os = "macos")]
        let times = {
            use std::os::darwin::fs::FileTimesExt;
            match self.birth_time {
                Some(value) => times.set_created(value.system_time()?),
                None => times,
            }
        };
        file.set_times(times)?;
        file.sync_all()?;

        let actual = Self::read(path, path, inspection)?;
        ensure!(
            actual.posix.mode == self.posix.mode
                && actual.posix.uid == self.posix.uid
                && actual.posix.gid == self.posix.gid
                && actual.accessed == self.accessed
                && actual.modified == self.modified
                && actual.attributes == self.attributes,
            "备份权限、所有者或时间戳校验失败"
        );
        #[cfg(target_os = "macos")]
        ensure!(actual.birth_time == self.birth_time, "备份创建时间校验失败");
        Ok(())
    }
}

impl Inventory {
    pub(crate) fn capture(root: &Path) -> Result<Self> {
        Self::capture_tree(
            root,
            false,
            if cfg!(target_os = "linux") {
                AttributeInspection::LinuxProcessVisible
            } else {
                AttributeInspection::DarwinAclAndXattr
            },
        )
    }

    pub(crate) fn capture_ext4(root: &Path) -> Result<Self> {
        Self::capture_tree(root, false, AttributeInspection::LinuxExt4)
    }

    fn capture_tree(root: &Path, backup: bool, inspection: AttributeInspection) -> Result<Self> {
        let mut entries = Vec::new();
        let dev = Posix::read(&fs::symlink_metadata(root)?)?.device;
        collect(root, root, dev, backup, inspection, &mut entries)?;
        Ok(Self {
            attribute_inspection: inspection,
            entries,
        })
    }

    /// True when this inventory carries the Linux ext4 ACL/xattr record set.
    pub(crate) fn is_ext4(&self) -> bool {
        self.attribute_inspection == AttributeInspection::LinuxExt4
    }

    /// Apply the verified metadata for `rel` to the already-staged file at
    /// `path`, before the caller renames it over the target. The per-entry
    /// restore and re-read check is the same one used for the backup copy:
    /// mode, owner/group, ACL/xattr and the recoverable atime/mtime must
    /// match, and any failure stops the caller with the target untouched.
    ///
    /// Returns `Ok(false)` when the verified preimage had no entry for `rel`
    /// (a target the operation created, such as a new sidecar). No owner,
    /// ACL or xattr is invented for a path that had no original.
    pub(crate) fn apply_to_staged(&self, rel: &str, path: &Path) -> Result<bool> {
        let Some(entry) = self.entries.iter().find(|entry| entry.path == rel) else {
            return Ok(false);
        };
        ensure!(!entry.directory, "备份条目 {rel} 是目录，不能作为替换目标");
        if let Err(err) = entry.restore_copy(path, self.attribute_inspection) {
            return Err(err.context(format!("应用并核验备份元数据 {rel}")));
        }
        Ok(true)
    }

    pub(crate) fn verify_backup(&self, root: &Path) -> Result<()> {
        let current = Self::capture_tree(root, true, self.attribute_inspection)?;
        ensure!(
            self.attribute_inspection == current.attribute_inspection
                && self.entries.len() == current.entries.len(),
            "备份元数据范围或检查平台与清单不一致"
        );
        for (expected, actual) in self.entries.iter().zip(current.entries) {
            // A copied inode has its own ctime, and ordinary reads can
            // change its atime. Compare the stable, recoverable attributes.
            ensure!(
                expected.path == actual.path
                    && expected.directory == actual.directory
                    && expected.posix.mode == actual.posix.mode
                    && expected.posix.uid == actual.posix.uid
                    && expected.posix.gid == actual.posix.gid
                    && expected.modified == actual.modified
                    && expected.attributes == actual.attributes
                    && (!cfg!(target_os = "macos") || expected.birth_time == actual.birth_time),
                "备份条目元数据与清单不一致：{}",
                if expected.path.is_empty() {
                    "."
                } else {
                    &expected.path
                }
            );
        }
        Ok(())
    }

    pub(crate) fn verify_source(&self, root: &Path) -> Result<()> {
        let current = Self::capture_tree(root, false, self.attribute_inspection)?;
        ensure!(
            self.entries.len() == current.entries.len(),
            "备份源树已变化"
        );
        for (before, after) in self.entries.iter().zip(current.entries) {
            // Reading the source may update atime. The pre-copy observation
            // is the timestamp written to and verified on the backup.
            ensure!(
                before.path == after.path
                    && before.directory == after.directory
                    && before.posix == after.posix
                    && before.modified == after.modified
                    && before.attributes == after.attributes
                    && before.birth_time == after.birth_time,
                "备份源条目在复制期间变化：{}",
                before.path
            );
        }
        Ok(())
    }

    pub(crate) fn restore_and_verify_copy(&self, root: &Path) -> Result<()> {
        // Children precede their parents so final directory timestamps are
        // installed after walking their contents.
        for entry in self.entries.iter().rev() {
            let path = root.join(&entry.path);
            entry
                .restore_copy(&path, self.attribute_inspection)
                .with_context(|| {
                    format!(
                        "验收备份元数据 {}",
                        if entry.path.is_empty() {
                            "."
                        } else {
                            &entry.path
                        }
                    )
                })?;
        }
        Ok(())
    }
}

fn collect(
    root: &Path,
    path: &Path,
    dev: u64,
    backup: bool,
    inspection: AttributeInspection,
    entries: &mut Vec<Entry>,
) -> Result<()> {
    let entry = Entry::read(root, path, inspection)
        .with_context(|| format!("检查备份源元数据 {}", path.display()))?;
    ensure!(
        entry.posix.device == dev,
        "备份源条目跨文件系统：{}",
        entry.path
    );
    let directory = entry.directory;
    entries.push(entry);
    if directory {
        let mut children = fs::read_dir(path)?.collect::<std::io::Result<Vec<_>>>()?;
        children.sort_by_key(fs::DirEntry::file_name);
        for child in children {
            let name = child.file_name();
            if path == root && (is_root_excluded(&name) || (backup && name == BACKUP_MANIFEST)) {
                continue;
            }
            collect(root, &child.path(), dev, backup, inspection, entries)?;
        }
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn open_copy(path: &Path) -> Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    Ok(fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn open_copy(_path: &Path) -> Result<File> {
    bail!("this platform has no verified metadata writer")
}
