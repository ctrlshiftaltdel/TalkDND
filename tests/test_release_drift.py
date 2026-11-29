"""Tests for the release manifest and the read-only drift diagnosis.

`scripts/check_drift.py` owns both the single classification rule and the
manifest generator; these tests exercise them directly (no second copy of the
rules) and prove that a diagnosis never touches the inspected tree.
"""
import importlib.util
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
import zipfile
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / 'scripts' / 'check_drift.py'
VALIDATOR = ROOT / 'scripts' / 'validate_kit.py'
BUILD = ROOT / 'scripts' / 'build_release.py'
VERSIONS = ROOT / 'scripts' / 'update_agentorch' / 'versions.py'


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


drift = load('check_drift_under_test', SCRIPT)
validate = load('validate_kit_under_test', VALIDATOR)

SUITE = 'Agent-Orchestration Starter Kit'
FORMAT = '1.7'

TREE_FILES = {
    'docs/orchestration.md': '# core contract\n',
    'editions/local/master.md': '# local edition\n',
    'docs/PROJECT.md': '- `edition`: `local`\n',
}


class FixtureTree:
    """A tiny project tree with a valid manifest; used by the diagnosis tests."""

    def __init__(self, tmp, files=None):
        self.root = Path(tmp)
        self.files = dict(TREE_FILES if files is None else files)
        for rel, text in self.files.items():
            self.write(rel, text)

    def write(self, rel, text):
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8')

    def packed(self):
        return {rel: (self.root / rel).read_bytes() for rel in self.manifest_paths()}

    def manifest_paths(self):
        return sorted(rel for rel in self.files if rel != drift.MANIFEST_NAME)

    def emit_manifest(self, **overrides):
        manifest = drift.build_manifest(self.packed(), SUITE, FORMAT)
        manifest.update(overrides)
        (self.root / drift.MANIFEST_NAME).write_text(
            drift.dumps_manifest(manifest), encoding='utf-8')
        return manifest

    def remove_manifest(self):
        (self.root / drift.MANIFEST_NAME).unlink()


def snapshot(root):
    """Every file's bytes + mtime_ns, keyed by relative path (read-only probe)."""
    state = {}
    for path in sorted(Path(root).rglob('*')):
        if path.is_file():
            stat = path.stat()
            state[path.relative_to(root).as_posix()] = (
                path.read_bytes(), stat.st_mtime_ns, stat.st_size)
    return state


def run_cli(*args, cwd=None):
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE='1')
    return subprocess.run([sys.executable, '-B', str(SCRIPT), *args],
                          capture_output=True, text=True, cwd=cwd, env=env)


class ManifestGenerationTests(unittest.TestCase):
    def test_entries_are_sorted_and_carry_the_contract_fields(self):
        files = {'editions/local/master.md': b'e', 'docs/orchestration.md': b'c',
                 'templates/plan.md': b't', 'docs/PROJECT.md': b'p'}
        manifest = drift.build_manifest(files, SUITE, FORMAT)
        self.assertEqual(sorted(manifest), ['files', 'format_version', 'schema_version', 'suite'])
        self.assertEqual(manifest['schema_version'], drift.MANIFEST_SCHEMA_VERSION)
        self.assertEqual(manifest['suite'], SUITE)
        self.assertEqual(manifest['format_version'], FORMAT)
        paths = [entry['path'] for entry in manifest['files']]
        self.assertEqual(paths, sorted(paths))
        for entry in manifest['files']:
            self.assertEqual(sorted(entry), ['category', 'path', 'sha256', 'size'])
            self.assertEqual(entry['size'], len(files[entry['path']]))
            self.assertRegex(entry['sha256'], r'^[0-9a-f]{64}$')

    def test_manifest_has_no_timestamp_and_is_byte_stable(self):
        files = {'docs/orchestration.md': b'# core\n', 'docs/orchestration.md': b'# boot\n'}
        first = drift.dumps_manifest(drift.build_manifest(files, SUITE, FORMAT))
        second = drift.dumps_manifest(drift.build_manifest(files, SUITE, FORMAT))
        self.assertEqual(first, second)
        payload = json.loads(first)
        for key in drift.FORBIDDEN_MANIFEST_KEYS:
            self.assertNotIn(key, payload)

    def test_hash_and_size_follow_lf_normalization(self):
        manifest = drift.build_manifest({'docs/orchestration.md': b'# a\r\n# b\r\n'},
                                        SUITE, FORMAT)
        entry = manifest['files'][0]
        self.assertEqual(entry['size'], len(b'# a\n# b\n'))
        self.assertEqual(entry['sha256'], drift.sha256_bytes(b'# a\n# b\n'))

    def test_binary_payload_is_hashed_verbatim(self):
        payload = b'\x00\x01binary'
        entry = drift.build_manifest({'LICENSE.md': payload}, SUITE, FORMAT)['files'][0]
        self.assertEqual(entry['sha256'], drift.sha256_bytes(payload))
        self.assertEqual(entry['size'], len(payload))

    def test_category_rule_is_single_and_complete(self):
        cases = {
            'AGENTS.md': 'core',
            'scripts/check_drift.py': 'core',
            'editions/github/master.md': 'edition',
            'templates/task-packet.md': 'template',
            'docs/PROJECT.md': 'project-profile',
            'PLAN.md': 'project-profile',
        }
        for path, expected in cases.items():
            with self.subTest(path=path):
                self.assertEqual(drift.classify_upstream(path), expected)

    def test_local_only_classification_separates_extensions_from_unknown(self):
        self.assertEqual(drift.classify_local('src/app.py'), 'project-extension')
        self.assertEqual(drift.classify_local('docs/design.md'), 'project-extension')
        self.assertEqual(drift.classify_local('PLAN.md'), 'project-profile')       # legacy root (<=1.3)
        self.assertEqual(drift.classify_local('docs/PLAN.md'), 'project-profile')  # current location (1.4)
        self.assertEqual(drift.classify_local('editions/local/EXTRA.md'), 'unknown')
        self.assertEqual(drift.classify_local('templates/EXTRA.md'), 'unknown')
        self.assertEqual(drift.classify_local('tests/test_project.py'), 'unknown')

    @unittest.skipUnless(BUILD.is_file(), 'build_release.py is repository-only')
    def test_two_archives_of_one_tree_are_byte_identical(self):
        builder = load('build_release_under_test', BUILD)
        files = {
            'docs/orchestration.md': b'# core\n',
            'editions/local/master.md': b'# edition\n',
            'docs/PROJECT.md': b'# project\n',
        }
        manifest = drift.build_manifest(files, SUITE, FORMAT)
        files[drift.MANIFEST_NAME] = drift.dumps_manifest(manifest).encode('utf-8')
        with tempfile.TemporaryDirectory() as tmp:
            first = Path(tmp) / 'a.zip'
            second = Path(tmp) / 'b.zip'
            builder.write_zip(first, files, 'agentorch-20260101')
            builder.write_zip(second, files, 'agentorch-20260101')
            self.assertEqual(drift.sha256_bytes(first.read_bytes()),
                             drift.sha256_bytes(second.read_bytes()))
            with zipfile.ZipFile(first) as archive:
                self.assertEqual(sorted(archive.namelist()), sorted(
                    f'agentorch-20260101/{rel}' for rel in files))


@unittest.skipUnless(BUILD.is_file(), 'build_release.py is repository-only')
class ReleaseAssetNamingTests(unittest.TestCase):
    """The public release name is a naming choice, not a format change.

    `--release-version 1.6` must produce `AgentOrch-1.6.zip` whose single
    top-level directory is `AgentOrch-1.6/`; the default date naming has to keep
    working because CI and the baseline-rebuild instructions still use it.
    """

    @classmethod
    def setUpClass(cls):
        cls.builder = load('build_release_naming_under_test', BUILD)

    def test_release_version_names_the_asset_and_top_dir(self):
        stem = self.builder.release_asset_stem(None, '1.6')
        self.assertEqual(stem, 'AgentOrch-1.6')
        self.assertEqual(f'{stem}.zip', 'AgentOrch-1.6.zip')
        self.assertEqual(f'{stem}/{drift.MANIFEST_NAME}', 'AgentOrch-1.6/MANIFEST.json')
        # The current 1.7.0 feature release keeps asset and top dir in lockstep,
        # and still rejects a tag-style `v` prefix.
        current = self.builder.release_asset_stem(None, '1.7.0')
        self.assertEqual(current, 'AgentOrch-1.7.0')
        self.assertEqual(f'{current}.zip', 'AgentOrch-1.7.0.zip')
        self.assertEqual(f'{current}/{drift.MANIFEST_NAME}', 'AgentOrch-1.7.0/MANIFEST.json')
        with self.assertRaises(SystemExit):
            self.builder.release_asset_stem(None, 'v1.7.0')

    def test_patch_release_version_is_allowed(self):
        self.assertEqual(self.builder.release_asset_stem(None, '1.6.1'), 'AgentOrch-1.6.1')
        self.assertEqual(self.builder.release_asset_stem(None, '1.6.2'), 'AgentOrch-1.6.2')
        self.assertEqual(self.builder.release_asset_stem(None, '1.6.3'), 'AgentOrch-1.6.3')
        self.assertEqual(self.builder.release_asset_stem(None, '1.7.0'), 'AgentOrch-1.7.0')

    def test_default_date_naming_still_works(self):
        self.assertEqual(self.builder.release_asset_stem('20261026'), 'agentorch-20261026')
        today = date.today().strftime('%Y%m%d')
        self.assertEqual(self.builder.release_asset_stem(), f'agentorch-{today}')

    def test_release_and_date_naming_never_combine(self):
        with self.assertRaises(SystemExit):
            self.builder.release_asset_stem('20261026', '1.6')

    def test_invalid_release_versions_are_rejected(self):
        for bad in ('v1.6', '1', '1.6.0.1', '1.6-rc1', 'latest', ''):
            with self.subTest(version=bad):
                with self.assertRaises(SystemExit):
                    self.builder.release_asset_stem(None, bad)

    def test_invalid_date_stamps_are_rejected(self):
        for bad in ('2026-10-26', '2026102', '202610266'):
            with self.subTest(stamp=bad):
                with self.assertRaises(SystemExit):
                    self.builder.release_asset_stem(bad)

    def test_archive_follows_the_release_stem_and_keeps_the_format_version(self):
        files = {
            'docs/orchestration.md': b'# core\n',
            'editions/local/master.md': b'# edition\n',
        }
        manifest = drift.build_manifest(files, SUITE, FORMAT)
        self.assertEqual(manifest['format_version'], FORMAT)
        files[drift.MANIFEST_NAME] = drift.dumps_manifest(manifest).encode('utf-8')
        with tempfile.TemporaryDirectory() as tmp:
            first = Path(tmp) / 'AgentOrch-1.6.zip'
            second = Path(tmp) / 'second.zip'
            self.builder.write_zip(first, files, 'AgentOrch-1.6')
            self.builder.write_zip(second, files, 'AgentOrch-1.6')
            self.assertEqual(drift.sha256_bytes(first.read_bytes()),
                             drift.sha256_bytes(second.read_bytes()))
            with zipfile.ZipFile(first) as archive:
                names = sorted(archive.namelist())
                shipped = json.loads(archive.read(f'AgentOrch-1.6/{drift.MANIFEST_NAME}'))
            self.assertEqual(names, sorted(f'AgentOrch-1.6/{rel}' for rel in files))
            self.assertIn('AgentOrch-1.6/MANIFEST.json', names)
            self.assertEqual(shipped['format_version'], FORMAT)

    def test_patch_archive_keeps_the_format_version_and_is_reproducible(self):
        """1.7.0 is a release number: the top dir follows it, the Format does not."""
        files = {
            'docs/orchestration.md': b'# core\n',
            'editions/local/master.md': b'# edition\n',
        }
        suite, format_version = drift.read_version(ROOT)
        self.assertEqual(format_version, '1.7')
        manifest = drift.build_manifest(files, suite, format_version)
        self.assertEqual(manifest['format_version'], '1.7')
        files[drift.MANIFEST_NAME] = drift.dumps_manifest(manifest).encode('utf-8')
        with tempfile.TemporaryDirectory() as tmp:
            first = Path(tmp) / 'AgentOrch-1.7.0.zip'
            second = Path(tmp) / 'second.zip'
            self.builder.write_zip(first, files, 'AgentOrch-1.7.0')
            self.builder.write_zip(second, files, 'AgentOrch-1.7.0')
            self.assertEqual(drift.sha256_bytes(first.read_bytes()),
                             drift.sha256_bytes(second.read_bytes()))
            with zipfile.ZipFile(first) as archive:
                names = sorted(archive.namelist())
                shipped = json.loads(archive.read(f'AgentOrch-1.7.0/{drift.MANIFEST_NAME}'))
            self.assertEqual(names, sorted(f'AgentOrch-1.7.0/{rel}' for rel in files))
            self.assertIn('AgentOrch-1.7.0/MANIFEST.json', names)
            self.assertEqual(shipped['format_version'], '1.7')

    def test_cli_rejects_a_v_prefixed_version_without_building(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = subprocess.run(
                [sys.executable, '-B', str(BUILD), '--release-version', 'v1.6',
                 '--output-dir', tmp], capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn('--release-version', result.stderr)
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_cli_rejects_date_and_release_version_together(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = subprocess.run(
                [sys.executable, '-B', str(BUILD), '--date', '20261026',
                 '--release-version', '1.6', '--output-dir', tmp],
                capture_output=True, text=True)
            self.assertEqual(result.returncode, 2)
            self.assertIn('not allowed with argument', result.stderr)
            self.assertEqual(list(Path(tmp).iterdir()), [])


class VersionConsistencyTests(unittest.TestCase):
    """Release tag, Format version and the updater's compatibility rules agree.

    Two rules can accept a release: the historical VERSION_MATCH rule (the tag's
    major.minor equals MANIFEST.json's format_version, which every published
    client still applies) and the explicit compatibility matrix of the current
    updater. A MAJOR release can keep the Format while the old rule still
    rejects it, so both rules need positive and negative assertions: a `v3.0.0`
    tag with Format `1.7` must fail the old rule and pass only the declared
    matrix, while a `v1.6` tag with a `1.5` Format version stays an
    UNSAFE_PACKAGE under the old rule.
    """

    @classmethod
    def setUpClass(cls):
        cls.versions = load('versions_under_test', VERSIONS)

    def release_version(self):
        text = (ROOT / 'VERSION.md').read_text(encoding='utf-8')
        match = re.search(r'^- Release version:\s*(\S+)', text, re.M)
        self.assertIsNotNone(match, 'VERSION.md must declare "Release version: <x.y>"')
        return match.group(1)

    def test_version_file_parses_as_suite_and_format_1_7(self):
        self.assertEqual(drift.read_version(ROOT), (SUITE, '1.7'))

    def test_release_tag_matches_the_format_version(self):
        release = self.release_version()
        _, format_version = drift.read_version(ROOT)
        self.assertEqual(release, '3.0.0')
        self.assertEqual(format_version, '1.7')
        # A MAJOR release number is not the Format contract: the current v3.0.0
        # candidate tag deliberately does NOT satisfy the historical rule, so the
        # published v1.7.0 client fails closed instead of installing a package
        # whose semantics it does not know. Both spellings of the tag must fail.
        self.assertFalse(self.versions.tag_matches_format(f'v{release}', format_version))
        self.assertFalse(self.versions.tag_matches_format('v3.0', format_version))
        # The historical rule keeps accepting every tag whose major.minor equals
        # the Format; the 1.7 patch tags still match Format 1.7.
        self.assertTrue(self.versions.tag_matches_format('v1.7', format_version))
        self.assertTrue(self.versions.tag_matches_format('v1.7.0', format_version))
        self.assertTrue(self.versions.tag_matches_format('v1.7.1', format_version))
        self.assertFalse(self.versions.tag_matches_format('v1.5', format_version))
        # Historical compatibility: the 1.6 patch tags still match Format 1.6,
        # and they must NOT be accepted by the current Format 1.7.
        self.assertTrue(self.versions.tag_matches_format('v1.6', '1.6'))
        self.assertTrue(self.versions.tag_matches_format('v1.6.1', '1.6'))
        self.assertTrue(self.versions.tag_matches_format('v1.6.2', '1.6'))
        self.assertTrue(self.versions.tag_matches_format('v1.6.3', '1.6'))
        self.assertFalse(self.versions.tag_matches_format('v1.6', format_version))
        self.assertFalse(self.versions.tag_matches_format('v1.6.1', format_version))
        self.assertFalse(self.versions.tag_matches_format('v1.6.2', format_version))
        self.assertFalse(self.versions.tag_matches_format('v1.6.3', format_version))
        self.assertFalse(self.versions.tag_matches_format('v1.5', '1.6'))
        # The current updater accepts v3.0.0 through its explicit matrix, which
        # is keyed on the package's Format, not on the release number: no matrix
        # and a matrix missing 1.7 must fail closed.
        declared = self.versions.format_compatibility(
            f'v{release}', format_version, self.versions.DECLARED_SUPPORTED_FORMATS)
        self.assertTrue(declared.accepted)
        self.assertEqual(declared.rule, self.versions.RULE_DECLARED_SUPPORTED_FORMAT)
        self.assertIn(format_version, self.versions.DECLARED_SUPPORTED_FORMATS)
        no_matrix = self.versions.format_compatibility(f'v{release}', format_version)
        self.assertFalse(no_matrix.accepted)
        self.assertIsNone(no_matrix.rule)
        missing_format = self.versions.format_compatibility(
            f'v{release}', '1.6', self.versions.DECLARED_SUPPORTED_FORMATS)
        self.assertFalse(missing_format.accepted)
        # A package that declares Format 3.0 is accepted by the *historical*
        # rule instead, because tag 3.0 equals Format 3.0; the matrix plays no
        # part. Keeping this assertion makes the two rules explicitly distinct
        # rather than implying the matrix gates every non-1.7 Format.
        format_3 = self.versions.format_compatibility(
            f'v{release}', '3.0', self.versions.DECLARED_SUPPORTED_FORMATS)
        self.assertTrue(format_3.accepted)
        self.assertEqual(format_3.rule, self.versions.RULE_TAG_MATCHES_FORMAT)
        # The published bridge (v1.7.1) also matches under the historical rule,
        # which is what makes the two-step upgrade path through it possible.
        self.assertTrue(self.versions.format_compatibility(
            'v1.7.1', format_version, self.versions.DECLARED_SUPPORTED_FORMATS).accepted)
        self.assertEqual(
            self.versions.format_compatibility(
                'v1.7.1', format_version, self.versions.DECLARED_SUPPORTED_FORMATS).rule,
            self.versions.RULE_TAG_MATCHES_FORMAT)

    def test_manifest_generated_from_version_file_records_format_1_7(self):
        suite, format_version = drift.read_version(ROOT)
        manifest = drift.build_manifest({'AGENTS.md': b'# agents\n'}, suite, format_version)
        self.assertEqual(manifest['format_version'], '1.7')
        shipped = json.loads(drift.dumps_manifest(manifest))
        self.assertEqual(shipped['format_version'], '1.7')
        self.assertEqual(shipped['suite'], SUITE)


class ManifestValidationTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.tree = FixtureTree(self.tmp.name)
        self.manifest = self.tree.emit_manifest()

    def tearDown(self):
        self.tmp.cleanup()

    def test_valid_manifest_passes(self):
        self.assertEqual(drift.validate_manifest(self.tree.root, self.manifest), [])

    def test_manifest_built_from_the_kit_passes(self):
        required = [rel for rel in validate.REQUIRED]
        files = {rel: (ROOT / rel).read_bytes() for rel in required}
        manifest = drift.build_manifest(files, SUITE, FORMAT)
        self.assertEqual(drift.manifest_structure_errors(manifest), [])
        self.assertEqual(drift.validate_manifest(ROOT, manifest), [])
        self.assertEqual(len(manifest['files']), len(required))

    def test_missing_file_is_reported(self):
        (self.tree.root / 'editions/local/master.md').unlink()
        errors = drift.validate_manifest(self.tree.root, self.manifest)
        self.assertTrue(any('missing on disk' in e for e in errors), errors)

    def test_hash_mismatch_is_reported(self):
        self.tree.write('docs/orchestration.md', '# tampered\n')
        errors = drift.validate_manifest(self.tree.root, self.manifest)
        self.assertTrue(any('sha256 does not match' in e for e in errors), errors)

    def test_size_mismatch_is_reported(self):
        manifest = json.loads(drift.dumps_manifest(self.manifest))
        manifest['files'][0]['size'] += 1
        errors = drift.validate_manifest(self.tree.root, manifest)
        self.assertTrue(any('size does not match' in e for e in errors), errors)

    def test_illegal_category_is_reported(self):
        manifest = json.loads(drift.dumps_manifest(self.manifest))
        manifest['files'][0]['category'] = 'vendor'
        errors = drift.manifest_structure_errors(manifest)
        self.assertTrue(any('unknown category' in e for e in errors), errors)

    def test_category_that_breaks_the_single_rule_is_reported(self):
        manifest = json.loads(drift.dumps_manifest(self.manifest))
        manifest['files'][0]['category'] = 'template'
        errors = drift.manifest_structure_errors(manifest)
        self.assertTrue(any('does not match the single classification rule' in e for e in errors), errors)

    def test_timestamp_is_rejected(self):
        manifest = json.loads(drift.dumps_manifest(self.manifest))
        manifest['generated_at'] = '2026-10-22T00:00:00Z'
        errors = drift.manifest_structure_errors(manifest)
        self.assertTrue(any('must not carry' in e for e in errors), errors)

    def test_unsorted_and_duplicate_paths_are_rejected(self):
        manifest = json.loads(drift.dumps_manifest(self.manifest))
        manifest['files'] = list(reversed(manifest['files']))
        errors = drift.manifest_structure_errors(manifest)
        self.assertTrue(any('not sorted' in e for e in errors), errors)
        manifest['files'] = [manifest['files'][0], manifest['files'][0]]
        errors = drift.manifest_structure_errors(manifest)
        self.assertTrue(any('duplicates path' in e for e in errors), errors)

    def test_path_escape_is_rejected(self):
        manifest = json.loads(drift.dumps_manifest(self.manifest))
        manifest['files'][0]['path'] = '../AGENTS.md'
        errors = drift.manifest_structure_errors(manifest)
        self.assertTrue(any('must not contain' in e for e in errors), errors)

    def test_manifest_does_not_list_itself(self):
        files = {'docs/orchestration.md': b'c', drift.MANIFEST_NAME: b'{}'}
        manifest = drift.build_manifest(files, SUITE, FORMAT)
        self.assertEqual([entry['path'] for entry in manifest['files']],
                         ['docs/orchestration.md'])

    def test_schema_newer_than_supported_is_not_a_structure_error(self):
        manifest = json.loads(drift.dumps_manifest(self.manifest))
        manifest['schema_version'] = max(drift.SUPPORTED_MANIFEST_SCHEMAS) + 1
        self.assertEqual(drift.validate_manifest(self.tree.root, manifest), [])


class DiagnosisTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.tree = FixtureTree(self.tmp.name)
        self.tree.emit_manifest()

    def tearDown(self):
        self.tmp.cleanup()

    def paths(self, report, key):
        return [item['path'] for item in report['findings'][key]]

    def test_clean_tree(self):
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['status'], 'clean')
        self.assertEqual(report['exit_code'], 0)
        self.assertEqual(report['summary']['checked'], len(TREE_FILES))
        for key in ('missing', 'modified', 'unknown', 'extensions'):
            self.assertEqual(report['findings'][key], [])

    def test_modified_core_file_is_drift(self):
        self.tree.write('docs/orchestration.md', '# changed contract\n')
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['status'], 'drift')
        self.assertEqual(report['exit_code'], 2)
        self.assertEqual(self.paths(report, 'modified'), ['docs/orchestration.md'])
        item = report['findings']['modified'][0]
        self.assertEqual(item['category'], 'core')
        self.assertNotEqual(item['expected_sha256'], item['actual_sha256'])

    def test_missing_core_file_is_drift(self):
        (self.tree.root / 'editions/local/master.md').unlink()
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['exit_code'], 2)
        self.assertEqual(self.paths(report, 'missing'), ['editions/local/master.md'])

    def test_project_extension_is_reported_but_not_drift(self):
        self.tree.write('src/app.py', 'print("project code")\n')
        self.tree.write('docs/notes.md', '# notes\n')
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['status'], 'clean')
        self.assertEqual(report['exit_code'], 0)
        self.assertEqual(sorted(self.paths(report, 'extensions')),
                         ['docs/notes.md', 'src/app.py'])
        self.assertEqual(report['findings']['unknown'], [])
        self.assertTrue(any('extensions' in note for note in report['notes']))

    def test_extra_file_in_an_upstream_directory_is_unknown_and_drift(self):
        self.tree.write('editions/local/EXTRA.md', '# leftover from another version\n')
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['exit_code'], 2)
        self.assertEqual(self.paths(report, 'unknown'), ['editions/local/EXTRA.md'])
        self.assertNotIn('editions/local/EXTRA.md', self.paths(report, 'extensions'))

    def test_project_profile_edit_is_not_drift(self):
        self.tree.write('docs/PROJECT.md', '- `edition`: `github`\n')
        self.tree.write('PLAN.md', '# design goals\n')
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['status'], 'clean')
        self.assertEqual(sorted(self.paths(report, 'project_profile')),
                         ['PLAN.md', 'docs/PROJECT.md'])
        self.assertEqual(report['findings']['modified'], [])

    def test_tree_without_manifest_reports_unknown_version(self):
        self.tree.remove_manifest()
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['status'], 'version-unknown')
        self.assertEqual(report['exit_code'], 2)
        self.assertFalse(report['manifest']['present'])
        self.assertIsNone(report['version_span']['supported'])
        self.assertEqual(report['findings'], drift._empty_findings())
        self.assertTrue(any('baseline' in note for note in report['notes']))
        self.assertTrue(any('never guesses' in note for note in report['notes']))

    def test_newer_manifest_schema_is_reported_as_drift(self):
        self.tree.emit_manifest(schema_version=max(drift.SUPPORTED_MANIFEST_SCHEMAS) + 1)
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['status'], 'drift')
        self.assertFalse(report['version_span']['supported'])
        self.assertTrue(any('outside this tool' in note for note in report['notes']))

    def test_crlf_checkout_is_not_reported_as_modified(self):
        path = self.tree.root / 'docs/orchestration.md'
        path.write_bytes(b'# core contract\r\n')
        report = drift.diagnose(self.tree.root)
        self.assertEqual(report['findings']['modified'], [])

    def test_diagnosis_writes_nothing(self):
        self.tree.write('src/app.py', 'x = 1\n')
        self.tree.write('editions/local/EXTRA.md', 'extra\n')
        before = snapshot(self.tree.root)
        drift.diagnose(self.tree.root)
        result = run_cli(str(self.tree.root), cwd=str(self.tree.root))
        self.assertIn(result.returncode, (0, 2), result.stderr)
        self.assertEqual(snapshot(self.tree.root), before)

    def test_invalid_root_is_a_tool_error(self):
        missing = self.tree.root / 'does-not-exist'
        result = run_cli(str(missing))
        self.assertEqual(result.returncode, 1)
        self.assertIn('ERROR', result.stderr)
        self.assertIn('does not exist', result.stderr)

    def test_file_as_root_is_a_tool_error(self):
        result = run_cli(str(self.tree.root / 'docs/orchestration.md'))
        self.assertEqual(result.returncode, 1)
        self.assertIn('not a directory', result.stderr)

    def test_malformed_manifest_is_a_tool_error(self):
        (self.tree.root / drift.MANIFEST_NAME).write_text('{not json', encoding='utf-8')
        result = run_cli(str(self.tree.root))
        self.assertEqual(result.returncode, 1)
        self.assertIn('not valid JSON', result.stderr)

    def test_unsorted_manifest_is_a_tool_error(self):
        manifest = json.loads(drift.dumps_manifest(drift.build_manifest(
            self.tree.packed(), SUITE, FORMAT)))
        manifest['files'] = list(reversed(manifest['files']))
        (self.tree.root / drift.MANIFEST_NAME).write_text(
            json.dumps(manifest), encoding='utf-8')
        result = run_cli(str(self.tree.root))
        self.assertEqual(result.returncode, 1)
        self.assertIn('is invalid', result.stderr)


class SkipDirsTests(unittest.TestCase):
    """Build output and tool caches must not drown the drift report.

    A project that vendors a Rust crate, runs pytest, or indexes itself with
    codegraph / opencode would otherwise report thousands of generated files as
    `extension` — and as `unknown` when the cache sits inside an upstream
    namespace, which would turn a clean tree into a false drift.
    """

    SKIPPED = (
        'tools/app/target/debug/x',
        '.pytest_cache/x',
        '.codegraph/x',
        '.opencode/x',
        'tests/.pytest_cache/x',   # inside an upstream namespace: would be `unknown`
    )

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.tree = FixtureTree(self.tmp.name)
        self.tree.emit_manifest()
        for rel in self.SKIPPED:
            self.tree.write(rel, 'generated\n')
        self.tree.write('src/app.py', 'x = 1\n')

    def tearDown(self):
        self.tmp.cleanup()

    def test_iter_local_files_prunes_build_and_cache_directories(self):
        found = drift.iter_local_files(self.tree.root)
        self.assertIn('src/app.py', found)
        for rel in self.SKIPPED:
            self.assertNotIn(rel, found)

    def test_report_does_not_list_them_as_extension_or_unknown(self):
        report = drift.diagnose(self.tree.root)
        reported = [item['path'] for key in ('extensions', 'unknown')
                    for item in report['findings'][key]]
        self.assertEqual(reported, ['src/app.py'])
        self.assertEqual(report['status'], 'clean')
        self.assertEqual(report['exit_code'], 0)


class CliContractTests(unittest.TestCase):
    REPORT_KEYS = {'exit_code', 'findings', 'manifest', 'notes', 'report_schema_version',
                   'root', 'status', 'summary', 'tool', 'version_span'}

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.tree = FixtureTree(self.tmp.name)
        self.tree.emit_manifest()

    def tearDown(self):
        self.tmp.cleanup()

    def test_json_mode_prints_only_json_on_stdout(self):
        self.tree.write('docs/orchestration.md', '# changed\n')
        result = run_cli(str(self.tree.root), '--json')
        self.assertEqual(result.returncode, 2, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report['status'], 'drift')
        self.assertEqual(report['exit_code'], 2)
        self.assertEqual(report['report_schema_version'], drift.REPORT_SCHEMA_VERSION)
        self.assertEqual(set(report), self.REPORT_KEYS)
        self.assertEqual(report['findings']['modified'][0]['path'], 'docs/orchestration.md')
        self.assertIn('status: drift', result.stderr)

    def test_json_mode_reports_clean_with_exit_zero(self):
        result = run_cli(str(self.tree.root), '--json')
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(report['status'], 'clean')
        self.assertEqual(report['exit_code'], 0)

    def test_json_error_keeps_the_same_top_level_keys(self):
        result = run_cli(str(self.tree.root / 'nope'), '--json')
        self.assertEqual(result.returncode, 1)
        report = json.loads(result.stdout)
        self.assertEqual(set(report), self.REPORT_KEYS | {'error'})
        self.assertEqual(report['status'], 'error')
        self.assertEqual(report['exit_code'], 1)

    def test_human_mode_prints_a_summary(self):
        self.tree.write('src/app.py', 'x = 1\n')
        result = run_cli(str(self.tree.root))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('status: clean', result.stdout)
        self.assertIn('[extension] src/app.py', result.stdout)
        self.assertEqual(result.stderr, '')


class ValidateKitManifestTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_repository_without_manifest_skips_the_check(self):
        self.assertEqual(validate.check_release_manifest(ROOT), [])

    def test_present_manifest_with_wrong_hash_is_reported(self):
        (self.root / 'AGENTS.md').write_text('# agents\n', encoding='utf-8')
        manifest = drift.build_manifest({'AGENTS.md': b'# other\n'}, SUITE, FORMAT)
        (self.root / drift.MANIFEST_NAME).write_text(
            drift.dumps_manifest(manifest), encoding='utf-8')
        errors = validate.check_release_manifest(self.root)
        self.assertTrue(any('sha256 does not match' in e for e in errors), errors)
        self.assertTrue(any('does not list required file' in e for e in errors), errors)

    def test_malformed_manifest_is_reported(self):
        (self.root / drift.MANIFEST_NAME).write_text('nope', encoding='utf-8')
        errors = validate.check_release_manifest(self.root)
        self.assertTrue(any('not valid JSON' in e for e in errors), errors)

    def test_manifest_is_not_part_of_the_required_list(self):
        self.assertNotIn(drift.MANIFEST_NAME, validate.REQUIRED)
        self.assertIn('scripts/check_drift.py', validate.REQUIRED)
        self.assertIn('tests/test_release_drift.py', validate.REQUIRED)


# Frozen REQUIRED list from published tag v1.7.0. Shallow CI cannot
# `git show` that tag, and a release package has no .git.
PUBLISHED_V170_REQUIRED = (
    'AGENTS.md',
    'LICENSE.md',
    'VERSION.md',
    'kit/orchestration.md',
    'editions/github/active-task-registry.md',
    'editions/github/issue-template.md',
    'editions/github/execution.md',
    'editions/github/master.md',
    'editions/github/pr-template.md',
    'editions/local/master.md',
    'editions/local/execution.md',
    'templates/architecture/README.md',
    'templates/architecture/contract.example.json',
    'templates/contract-decision-log.md',
    'templates/design.md',
    'templates/implementation-plan.md',
    'templates/metrics.md',
    'templates/milestone-audit.md',
    'templates/plan.md',
    'templates/project.md',
    'templates/project-charter.md',
    'templates/review-checklist.md',
    'templates/runtime-capability.md',
    'templates/task-packet.md',
    'templates/gitignore.snippet',
    'templates/self-improvement/README.md',
    'templates/self-improvement/closure-report.md',
    'templates/self-improvement/proposal.md',
    'templates/self-improvement/sources.example.json',
    'templates/self-improvement/task-packet.md',
    'scripts/architecture/__init__.py',
    'scripts/architecture/check.py',
    'scripts/architecture/contract.py',
    'scripts/architecture/report.py',
    'scripts/architecture/rules.py',
    'scripts/architecture/adapters/__init__.py',
    'scripts/architecture/adapters/python_ast.py',
    'scripts/architecture/adapters/rust.py',
    'scripts/agent_selection/__init__.py',
    'scripts/agent_selection/scope.py',
    'scripts/agent_selection/local_store.py',
    'scripts/agent_selection/runtime_adapter.py',
    'scripts/agent_selection/discovery.py',
    'scripts/agent_selection/roles.py',
    'scripts/agent_selection/model_selection.py',
    'scripts/agent_selection/feedback.py',
    'scripts/agent_selection/model_sources/__init__.py',
    'scripts/agent_selection/model_sources/snapshot.py',
    'scripts/agent_selection/model_sources/artificial_analysis.py',
    'scripts/check_drift.py',
    'scripts/check_scope.py',
    'scripts/orchestrator.py',
    'scripts/report_metrics.py',
    'scripts/run_delivery_scenarios.py',
    'scripts/validate_kit.py',
    'scripts/self_improvement/__init__.py',
    'scripts/self_improvement/cli.py',
    'scripts/self_improvement/collect.py',
    'scripts/self_improvement/lessons.py',
    'scripts/self_improvement/orchestration.py',
    'scripts/self_improvement/pipeline.py',
    'scripts/self_improvement/planning.py',
    'scripts/self_improvement/sources.py',
    'scripts/self_improvement/untrusted.py',
    'scripts/update_agentorch/__init__.py',
    'scripts/update_agentorch/__main__.py',
    'scripts/update_agentorch/classify.py',
    'scripts/update_agentorch/cli.py',
    'scripts/update_agentorch/engine.py',
    'scripts/update_agentorch/entry.py',
    'scripts/update_agentorch/package.py',
    'scripts/update_agentorch/report.py',
    'scripts/update_agentorch/sources.py',
    'scripts/update_agentorch/versions.py',
    'scripts/update_agentorch/workspace.py',
    'tests/architecture/__init__.py',
    'tests/architecture/test_architecture_checker.py',
    'tests/agent_selection/__init__.py',
    'tests/agent_selection/test_scope.py',
    'tests/agent_selection/test_local_store.py',
    'tests/agent_selection/support.py',
    'tests/agent_selection/test_runtime_adapter.py',
    'tests/agent_selection/test_discovery.py',
    'tests/agent_selection/test_roles.py',
    'tests/agent_selection/test_model_selection.py',
    'tests/agent_selection/test_feedback.py',
    'tests/agent_selection/test_e2e.py',
    'tests/agent_selection/model_sources/__init__.py',
    'tests/agent_selection/model_sources/fixtures.py',
    'tests/agent_selection/model_sources/test_snapshot.py',
    'tests/agent_selection/model_sources/test_artificial_analysis.py',
    'tests/self_improvement/__init__.py',
    'tests/self_improvement/loop_support.py',
    'tests/self_improvement/support.py',
    'tests/self_improvement/test_acceptance_report.py',
    'tests/self_improvement/test_collection.py',
    'tests/self_improvement/test_lesson_lifecycle.py',
    'tests/self_improvement/test_orchestration.py',
    'tests/self_improvement/test_pipeline.py',
    'tests/self_improvement/test_planning.py',
    'tests/self_improvement/test_registry.py',
    'tests/self_improvement/test_routing.py',
    'tests/test_check_scope.py',
    'tests/test_orchestrator.py',
    'tests/test_release_drift.py',
    'tests/test_report_metrics.py',
    'tests/test_run_delivery_scenarios.py',
    'tests/test_update_entry.py',
    'tests/test_validate_kit.py',
    'tests/update_agentorch/__init__.py',
    'tests/update_agentorch/support.py',
    'tests/update_agentorch/test_classification.py',
    'tests/update_agentorch/test_dependencies.py',
    'tests/update_agentorch/test_engine.py',
    'tests/update_agentorch/test_entry_release.py',
    'tests/update_agentorch/test_package.py',
    'tests/update_agentorch/test_versions_and_sources.py',
)


@unittest.skipUnless(BUILD.is_file(), 'build_release.py is repository-only')
class PackagedDocRuleTests(unittest.TestCase):
    """Only the core contract may reach the package from docs/.

    The contract now lives under docs/, so the old blanket "no docs/ segment"
    rule cannot simply be relaxed: it has to become a single-file allowlist, or
    every design draft and plan in docs/ would ride along in the release.
    """

    @classmethod
    def setUpClass(cls):
        cls.builder = load('build_release_doc_rule_under_test', BUILD)

    def test_allowlist_is_exactly_the_core_contract(self):
        self.assertEqual(self.builder.PACKAGE_DOC_PATHS, set())
        self.assertEqual(validate.CORE_DOC, 'kit/orchestration.md')
        self.assertNotIn('docs/orchestration.md', validate.REQUIRED)
        self.assertFalse(any(rel.startswith('docs/') for rel in validate.REQUIRED))
        self.assertNotIn('docs', self.builder.FORBIDDEN_SEGMENTS)

    def test_published_v1_7_0_classifier_blocks_only_the_retired_edition(self):
        """The published updater treats docs/ as project-owned and a missing
        baseline file as a blocking removal. This release creates no docs/ entry;
        the only removals are the retired `editions/local/` files, which is the
        documented fail-closed path (stay on Release v2.0.0 or migrate).

        The published REQUIRED list is frozen here. CI checkouts are shallow and
        do not have the v1.7.0 tag, so this test must not call git.
        """
        required = set(validate.REQUIRED)
        self.assertIn('kit/orchestration.md', required)
        owned_prefixes = (
            'docs/', 'src/', '.github/', '.local/', '.orchestration/',
            '.worktrees/', '.workbuddy/', 'release/',
        )
        shipped_owned = [rel for rel in required if rel.startswith(owned_prefixes)]
        self.assertEqual(shipped_owned, [])
        self.assertEqual(sorted(set(PUBLISHED_V170_REQUIRED) - required),
                         ['editions/local/execution.md', 'editions/local/master.md'])

    def test_the_real_package_ships_only_the_contract_from_docs(self):
        files = self.builder.collect_sources(validate.REQUIRED)
        shipped_docs = sorted(path for path in files if 'docs' in path.split('/'))
        self.assertEqual(shipped_docs, [])
        self.assertIn(validate.CORE_DOC, files)

    def test_any_other_docs_source_is_a_build_error(self):
        for rel in ('docs/design/resource-locks.md', 'docs/README.md',
                    'docs/implementation-plan.md'):
            with self.subTest(rel=rel), self.assertRaises(SystemExit):
                self.builder.collect_sources([rel])


@unittest.skipUnless(BUILD.is_file(), 'build_release.py is repository-only')
class PackageSetRuleTests(unittest.TestCase):
    """Self-check (a): the packaged set must equal REQUIRED + MANIFEST.json.

    Both directions are negative-tested here without building a whole archive:
    a file that silently stopped shipping and a file that should never ship are
    different defects, and an exit code alone cannot tell them apart.
    """

    @classmethod
    def setUpClass(cls):
        cls.builder = load('build_release_package_set_under_test', BUILD)

    def errors(self, packaged, required=('AGENTS.md', 'docs/orchestration.md')):
        return self.builder.package_set_errors(list(packaged), list(required))

    def test_exact_set_passes(self):
        self.assertEqual(
            self.errors(['AGENTS.md', 'docs/orchestration.md', drift.MANIFEST_NAME]), [])

    def test_missing_required_file_is_reported(self):
        errors = self.errors(['AGENTS.md', drift.MANIFEST_NAME])
        self.assertTrue(any('missing REQUIRED files: docs/orchestration.md' in e for e in errors), errors)

    def test_extra_file_is_reported(self):
        errors = self.errors(
            ['AGENTS.md', 'docs/orchestration.md', drift.MANIFEST_NAME,
             'docs/design/resource-locks.md'])
        self.assertTrue(any('not in REQUIRED' in e and 'docs/design/resource-locks.md' in e
                            for e in errors), errors)

    def test_missing_manifest_is_reported(self):
        errors = self.errors(['AGENTS.md', 'docs/orchestration.md'])
        self.assertTrue(any(drift.MANIFEST_NAME in e for e in errors), errors)

    def test_duplicate_package_entry_is_reported(self):
        errors = self.errors(['AGENTS.md', 'AGENTS.md', 'docs/orchestration.md',
                              drift.MANIFEST_NAME])
        self.assertTrue(any('lists a file more than once' in e for e in errors), errors)


if __name__ == '__main__':
    unittest.main()
