//! Private platform adapter for backup metadata: the only place in `talkdnd`
//! allowed to use `unsafe`.
//!
//! The parent module decides *what* has to be preserved and verifies the
//! result by re-reading the entry. This module owns *how* the operating system
//! is asked, and is the single FFI boundary in the crate:
//!
//! * [`read_ext4_attributes`], [`set_ext4_attributes`], [`set_ext4_owner`] —
//!   Linux ACL/xattr capture/restore and owner/group preservation
//!   (`flistxattr`, `fgetxattr`, `fsetxattr`, `fremovexattr`, `fchown`);
//! * [`inspect_attributes`] — the fail-closed pre-check that this backup can
//!   preserve everything the source carries (`llistxattr` on Linux,
//!   `flistxattr` plus `acl_get_fd_np` on macOS).
//!
//! Every entry point has a safe signature and only accepts live [`File`]
//! descriptors / owned buffers, so callers cannot observe raw pointers. Each
//! `unsafe` block carries the `SAFETY:` note stating the invariant it relies
//! on. Platforms without a verified implementation fail closed here instead of
//! writing metadata the verification step could not re-read.

#![allow(unsafe_code)]

use std::fs::{File, Metadata};
use std::path::Path;

#[cfg(not(target_os = "linux"))]
use anyhow::bail;
use anyhow::Result;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use anyhow::{ensure, Context};

#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::open_copy;
use super::Attribute;

#[cfg(target_os = "linux")]
use std::ffi::CString;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::os::fd::AsRawFd;

#[cfg(target_os = "linux")]
pub(super) fn read_ext4_attributes(path: &Path) -> Result<Vec<Attribute>> {
    let file = open_copy(path)?;
    let fd = file.as_raw_fd();
    // SAFETY: the descriptor is live; each output buffer stays live and is
    // writable for the specified length. Size zero queries the required size.
    let names = read_xattr_bytes(|ptr, len| unsafe { libc::flistxattr(fd, ptr.cast(), len) })?;
    ensure!(
        names.is_empty() || names.last() == Some(&0),
        "ACL/xattr 列表不完整"
    );
    let mut attributes = Vec::new();
    for name_with_nul in names.split_inclusive(|byte| *byte == 0) {
        let name = name_with_nul
            .strip_suffix(&[0])
            .context("ACL/xattr 名称不完整")?;
        ensure!(!name.is_empty(), "ACL/xattr 名称为空");
        let native = CString::new(name)?;
        // SAFETY: the descriptor and NUL-terminated name are live throughout
        // the call and the output buffer is writable for the supplied length.
        let value =
            read_xattr_bytes(|ptr, len| unsafe { libc::fgetxattr(fd, native.as_ptr(), ptr, len) })?;
        attributes.push(Attribute {
            name: name.to_vec(),
            value,
        });
    }
    attributes.sort_by(|a, b| a.name.cmp(&b.name));
    ensure!(
        attributes
            .windows(2)
            .all(|pair| pair[0].name != pair[1].name),
        "重复的 ACL/xattr 名称"
    );
    Ok(attributes)
}

#[cfg(target_os = "linux")]
fn read_xattr_bytes(
    mut read: impl FnMut(*mut libc::c_void, usize) -> libc::ssize_t,
) -> Result<Vec<u8>> {
    let size = read(std::ptr::null_mut(), 0);
    if size < 0 {
        return Err(std::io::Error::last_os_error()).context("无法读取 ACL/xattr 长度");
    }
    let mut bytes = vec![0; usize::try_from(size)?];
    let actual = read(bytes.as_mut_ptr().cast(), bytes.len());
    if actual < 0 {
        return Err(std::io::Error::last_os_error()).context("无法读取 ACL/xattr 内容");
    }
    ensure!(actual == size, "ACL/xattr 读取期间已变化");
    Ok(bytes)
}

#[cfg(target_os = "linux")]
pub(super) fn set_ext4_owner(file: &File, uid: u32, gid: u32) -> Result<()> {
    // SAFETY: file owns a live descriptor for this call.
    if unsafe { libc::fchown(file.as_raw_fd(), uid, gid) } != 0 {
        return Err(std::io::Error::last_os_error()).context("无法保留备份所有者或组");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn set_ext4_attributes(
    file: &File,
    before: &[Attribute],
    desired: &[Attribute],
) -> Result<()> {
    let fd = file.as_raw_fd();
    for old in before {
        if !desired.iter().any(|new| old.name == new.name) {
            let name = CString::new(old.name.as_slice())?;
            // SAFETY: the descriptor and NUL-terminated name stay live for the call.
            if unsafe { libc::fremovexattr(fd, name.as_ptr()) } != 0 {
                return Err(std::io::Error::last_os_error())
                    .context("无法清除备份继承的 ACL/xattr");
            }
        }
    }
    for attr in desired {
        if !before.iter().any(|old| old == attr) {
            let name = CString::new(attr.name.as_slice())?;
            // SAFETY: the descriptor, NUL-terminated name and value bytes stay live.
            let result = unsafe {
                libc::fsetxattr(
                    fd,
                    name.as_ptr(),
                    attr.value.as_ptr().cast(),
                    attr.value.len(),
                    0,
                )
            };
            if result != 0 {
                return Err(std::io::Error::last_os_error()).context("无法保留 ACL/xattr");
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn inspect_attributes(path: &Path, _metadata: &Metadata) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let native = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: the input is NUL-terminated. The null output with size zero
    // asks the kernel for the size of the visible attribute name list.
    let result = unsafe { libc::llistxattr(native.as_ptr(), std::ptr::null_mut(), 0) };
    require_empty_attribute_list(result)
}

#[cfg(target_os = "macos")]
pub(super) fn inspect_attributes(path: &Path, metadata: &Metadata) -> Result<()> {
    use std::os::darwin::fs::MetadataExt;

    // Darwin's <sys/acl.h> declares acl_t as an opaque pointer and
    // ACL_TYPE_EXTENDED as an acl_type_t enum value.
    const ACL_TYPE_EXTENDED: libc::c_uint = 0x100;
    // SAFETY: these declarations mirror the documented Darwin prototypes in
    // <sys/acl.h> and the symbols live in libSystem, which every macOS binary
    // already links. Each call still needs a live descriptor, asserted below.
    unsafe extern "C" {
        fn acl_get_fd_np(fd: libc::c_int, acl_type: libc::c_uint) -> *mut libc::c_void;
        fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
    }

    ensure!(metadata.st_flags() == 0, "无法保留 macOS 文件标志");
    let file = open_copy(path)?;
    let fd = file.as_raw_fd();
    // SAFETY: file owns fd throughout both calls. The null output with size
    // zero asks the kernel for the size of the attribute name list.
    require_empty_attribute_list(unsafe { libc::flistxattr(fd, std::ptr::null_mut(), 0, 0) })?;
    // SAFETY: file owns a live descriptor for this call and the ACL type is
    // the documented extended-ACL selector.
    let acl = unsafe { acl_get_fd_np(fd, ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        // With a live descriptor, ENOENT means the file security record has
        // no ACL. Every other error makes the backup unverifiable.
        let error = std::io::Error::last_os_error();
        ensure!(
            error.raw_os_error() == Some(libc::ENOENT),
            "无法检查 macOS ACL：{error}"
        );
        return Ok(());
    }
    // SAFETY: a non-null return is storage owned by this call and is released
    // exactly once here.
    unsafe { acl_free(acl) };
    bail!("存在当前备份无法保留的 ACL")
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn require_empty_attribute_list(result: libc::ssize_t) -> Result<()> {
    if result < 0 {
        return Err(std::io::Error::last_os_error()).context("无法检查 ACL 或扩展属性");
    }
    ensure!(result == 0, "存在当前备份无法保留的 ACL 或扩展属性");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn read_ext4_attributes(_path: &Path) -> Result<Vec<Attribute>> {
    bail!("ext4 backup attributes require Linux")
}

#[cfg(not(target_os = "linux"))]
pub(super) fn set_ext4_attributes(
    _file: &File,
    _before: &[Attribute],
    _desired: &[Attribute],
) -> Result<()> {
    bail!("ext4 backup attributes require Linux")
}

#[cfg(not(target_os = "linux"))]
pub(super) fn set_ext4_owner(_file: &File, _uid: u32, _gid: u32) -> Result<()> {
    bail!("ext4 backup ownership requires Linux")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn inspect_attributes(_path: &Path, _metadata: &Metadata) -> Result<()> {
    bail!("this platform has no verified ACL or extended attribute inspection")
}
