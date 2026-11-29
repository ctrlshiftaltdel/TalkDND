"""Structural tests for scripts/validate_kit.py (evidence matrix contract).

The field names / status enum are read back from the core contract
(`kit/orchestration.md` in the 1.7.1 bridge layout), so these tests fail if the
authoritative definition and the validator drift apart.
"""
import contextlib, importlib.util, json, os, re, shutil, subprocess, sys, tempfile, unittest
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).resolve().parents[1] / 'scripts' / 'validate_kit.py'
spec = importlib.util.spec_from_file_location('validate_kit', SCRIPT)
validate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(validate)

DRIFT_SCRIPT = Path(__file__).resolve().parents[1] / 'scripts' / 'check_drift.py'
drift_spec = importlib.util.spec_from_file_location('check_drift_for_validate_kit_tests', DRIFT_SCRIPT)
drift = importlib.util.module_from_spec(drift_spec)
drift_spec.loader.exec_module(drift)

ROOT = SCRIPT.parents[1]
HEAD = 'a' * 40
# Repository-only documents and the release builder never ship, so the checks
# that read them are skipped inside a release package (same convention as the
# existing repository-only tests below).
UPSTREAM_CHECKOUT = (ROOT / 'docs' / 'upgrade.md').is_file()
BUILD_SCRIPT = ROOT / 'scripts' / 'build_release.py'


@contextlib.contextmanager
def recording_fs():
    """Record every os.stat / os.lstat / os.open path argument made in the block."""
    calls = []
    real_stat, real_lstat, real_open = os.stat, os.lstat, os.open

    def stat(path, *args, **kwargs):
        calls.append(('stat', os.fspath(path)))
        return real_stat(path, *args, **kwargs)

    def lstat(path, *args, **kwargs):
        calls.append(('lstat', os.fspath(path)))
        return real_lstat(path, *args, **kwargs)

    def opened(path, *args, **kwargs):
        calls.append(('open', os.fspath(path)))
        return real_open(path, *args, **kwargs)

    with mock.patch.object(os, 'stat', stat), \
            mock.patch.object(os, 'lstat', lstat), \
            mock.patch.object(os, 'open', opened):
        yield calls


def canonical():
    core = (ROOT / validate.CORE_DOC).read_text(encoding='utf-8')
    return validate.canonical_evidence_fields(core)


class TaskPacketMatrixTests(unittest.TestCase):
    def setUp(self):
        self.evidence_fields, self.status_values = canonical()
        self.structured = validate.canonical_packet_fields(
            (ROOT / validate.CORE_DOC).read_text(encoding='utf-8'))

    # --- builders -----------------------------------------------------------
    def header(self):
        return '| ' + ' | '.join(self.evidence_fields) + ' |'

    def row(self, ac='AC-1', status='PASS', actual='3 tests passed', sha=HEAD,
            notes='(none)', ref='task record: evidence log 1'):
        cells = {
            'ac_id': ac,
            'method': '`python -m unittest`',
            'expected': 'tests pass',
            'actual': actual,
            'status': status,
            'environment': 'Linux, Python 3.12, github edition',
            'commit_sha': sha,
            'evidence_ref': ref,
            'notes': notes,
        }
        return '  | ' + ' | '.join(cells[name] for name in self.evidence_fields) + ' |'

    def packet(self, acs=None, rows=None, structured=None, head=HEAD, omit=(),
               resources=None, impact=True):
        acs = acs if acs is not None else [('x', 'AC-1', 'dry run writes nothing'),
                                           ('x', 'AC-2', 'existing behaviour unchanged')]
        rows = rows if rows is not None else [self.row('AC-1'), self.row('AC-2', actual='12 tests passed')]
        structured = structured if structured is not None else {
            name: 'N/A: covered by the criteria above' for name in self.structured}
        lines = []
        skipped = {validate.field_label(name) for name in omit}

        def add(label, value=''):
            if validate.field_label(label) in skipped:
                return
            lines.append(f'- **{label}:**' + (f' {value}' if value else ''))

        add('Task ID', 'SAMPLE-9001')
        add('Title', 'Add a dry-run flag')
        add('Goal / user-visible result', 'the export command can report without writing')
        add('Context', 'single command, no persisted state')
        add('Allowed paths', '`src/cli/export.py`')
        add('Forbidden paths', 'every other path in the repository')
        # `resources=None` means "field absent"; '' means "field present but empty".
        if resources is not None:
            add('declared_resources', resources)
        add('Dependencies (must be VERIFIED)', 'none')
        add('Acceptance criteria')
        for mark, ac_id, text in acs:
            lines.append(f'  - [{mark}] {ac_id}: {text}')
        for name in self.structured:
            add(name, structured.get(name, ''))
        if impact:
            add('Documentation impact')
            lines.append('  | path | status | change or reason |')
            lines.append('  |---|---|---|')
            lines.append('  | `docs/README.md` | UPDATE | added the gate section |')
        add('Validation commands', '`python -m unittest`')
        add('Baseline branch / commit', '`main` @ `1111111`')
        add('Expected branch / Worktree', '`task/9001-dry-run` / `.worktrees/9001-dry-run`')
        add('Evidence head SHA', head)
        add('Evidence matrix')
        if 'evidence matrix' not in omit:
            lines.append(f'  {self.header()}')
            lines.append('  |' + '---|' * len(self.evidence_fields))
            lines.extend(rows)
        add('Risks / human decisions', 'none identified')
        add('Delivery evidence', 'changed paths, Diff, head SHA, exit codes')
        add('Hard boundaries', 'no scope expansion, no self-approval, no merge')
        return '\n'.join(lines) + '\n'

    def errors(self, text):
        return validate.validate_task_packet(text, self.evidence_fields, self.status_values,
                                             label='packet', structured_fields=self.structured)

    # --- contract extraction ------------------------------------------------
    def test_canonical_fields_are_read_from_the_core_document(self):
        self.assertEqual(self.evidence_fields, [
            'ac_id', 'method', 'expected', 'actual', 'status',
            'environment', 'commit_sha', 'evidence_ref', 'notes',
        ])
        self.assertEqual(set(self.status_values), set(validate.STATUS_VALUES))
        self.assertEqual(self.structured, [
            'invariants', 'negative_cases', 'migration_cases',
            'integration_paths', 'unverified_assumptions',
        ])

    # --- legal packets ------------------------------------------------------
    def test_legal_packet_passes(self):
        self.assertEqual(self.errors(self.packet()), [])

    def test_legal_packet_with_not_applicable_evidence_passes(self):
        acs = [('x', 'AC-1', 'dry run writes nothing'),
               (' ', 'AC-2', 'only applies when a remote target is configured')]
        rows = [self.row('AC-1'),
                self.row('AC-2', status='NOT_APPLICABLE', actual='n/a', sha='(none)',
                         notes='the flag cannot affect this path')]
        self.assertEqual(self.errors(self.packet(acs=acs, rows=rows)), [])

    def test_legal_packet_with_unchecked_criterion_and_not_run_passes(self):
        acs = [('x', 'AC-1', 'migration fills defaults'), (' ', 'AC-2', 'v1 saves migrate too')]
        rows = [self.row('AC-1'),
                self.row('AC-2', status='NOT_RUN', actual='not executed: fixture missing',
                         ref='task record: no run recorded')]
        self.assertEqual(self.errors(self.packet(acs=acs, rows=rows)), [])

    # --- missing / empty required content -----------------------------------
    def test_missing_structured_field_is_reported(self):
        errors = self.errors(self.packet(omit=('negative_cases',)))
        self.assertTrue(any('missing structured field: negative_cases' in e for e in errors), errors)

    def test_missing_required_field_is_reported(self):
        errors = self.errors(self.packet(omit=('allowed paths',)))
        self.assertTrue(any('missing required field: allowed paths' in e for e in errors), errors)

    def test_empty_required_field_is_reported(self):
        errors = self.errors(self.packet().replace('- **Title:** Add a dry-run flag', '- **Title:**'))
        self.assertTrue(any('required field is empty: title' in e for e in errors), errors)

    def test_bare_na_without_reason_is_reported(self):
        errors = self.errors(self.packet(structured={'negative_cases': 'N/A'}))
        self.assertTrue(any('must give a reason after "N/A:"' in e for e in errors), errors)

    def test_empty_acceptance_criterion_is_reported(self):
        acs = [('x', 'AC-1', '')]
        errors = self.errors(self.packet(acs=acs, rows=[self.row('AC-1')]))
        self.assertTrue(any('has no checkable statement' in e for e in errors), errors)

    def test_acceptance_criterion_without_id_is_reported(self):
        errors = self.errors(self.packet().replace('  - [x] AC-1:', '  - [x] '))
        self.assertTrue(any('without an AC-<n> id' in e for e in errors), errors)

    def test_duplicate_acceptance_id_is_reported(self):
        acs = [('x', 'AC-1', 'one'), ('x', 'AC-1', 'two')]
        errors = self.errors(self.packet(acs=acs, rows=[self.row('AC-1')]))
        self.assertTrue(any('duplicate acceptance criterion id: AC-1' in e for e in errors), errors)

    # --- evidence mapping ---------------------------------------------------
    def test_acceptance_criterion_without_evidence_is_reported(self):
        acs = [('x', 'AC-1', 'first'), ('x', 'AC-2', 'second')]
        errors = self.errors(self.packet(acs=acs, rows=[self.row('AC-1'), self.row('AC-9')]))
        self.assertTrue(any('AC-2 has no evidence item' in e for e in errors), errors)
        self.assertTrue(any('references unknown acceptance criterion: AC-9' in e for e in errors), errors)

    def test_matrix_without_rows_is_reported(self):
        errors = self.errors(self.packet(rows=[]))
        self.assertTrue(any('has no evidence items' in e for e in errors), errors)

    def test_wrong_matrix_columns_are_reported(self):
        text = self.packet()
        text = text.replace(self.header(), '| ac_id | status |')
        self.assertTrue(any('columns must be exactly' in e for e in self.errors(text)))

    def test_evidence_item_with_missing_field_is_reported(self):
        rows = [self.row('AC-1').replace(' | (none) |', ' |'), self.row('AC-2')]
        errors = self.errors(self.packet(rows=rows))
        self.assertTrue(any('fields, expected' in e for e in errors), errors)

    # --- "not executed" must not become "passing" ---------------------------
    def test_not_run_cannot_satisfy_a_checked_criterion(self):
        rows = [self.row('AC-1'),
                self.row('AC-2', status='NOT_RUN', actual='not executed')]
        errors = self.errors(self.packet(rows=rows))
        self.assertTrue(any('AC-2 is marked as met but has NOT_RUN evidence' in e for e in errors), errors)

    def test_pass_status_with_not_run_text_is_reported(self):
        for phrasing in ('not run: environment missing', 'not executed: fixture missing'):
            with self.subTest(actual=phrasing):
                rows = [self.row('AC-1', actual=phrasing), self.row('AC-2')]
                errors = self.errors(self.packet(rows=rows))
                self.assertTrue(any('is PASS but reports not-run' in e for e in errors), errors)

    def test_unknown_status_is_reported(self):
        rows = [self.row('AC-1', status='OK'), self.row('AC-2')]
        self.assertTrue(any('unknown status: OK' in e for e in self.errors(self.packet(rows=rows))))

    def test_not_applicable_without_reason_is_reported(self):
        rows = [self.row('AC-1'), self.row('AC-2', status='NOT_APPLICABLE', actual='n/a', sha='(none)')]
        errors = self.errors(self.packet(rows=rows))
        self.assertTrue(any('NOT_APPLICABLE without a reason' in e for e in errors), errors)

    # --- evidence binding to the head SHA -----------------------------------
    def test_empty_actual_is_reported(self):
        rows = [self.row('AC-1', actual=''), self.row('AC-2')]
        self.assertTrue(any('empty actual' in e for e in self.errors(self.packet(rows=rows))))

    def test_empty_commit_sha_is_reported(self):
        rows = [self.row('AC-1', sha=''), self.row('AC-2')]
        self.assertTrue(any('empty commit_sha' in e for e in self.errors(self.packet(rows=rows))))

    def test_sha_mismatch_is_reported(self):
        rows = [self.row('AC-1', sha='b' * 40), self.row('AC-2')]
        errors = self.errors(self.packet(rows=rows))
        self.assertTrue(any('does not match the declared evidence head SHA' in e for e in errors), errors)

    def test_abbreviated_head_sha_is_reported(self):
        errors = self.errors(self.packet(head='abc1234'))
        self.assertTrue(any('must be a full 40-hex' in e for e in errors), errors)

    # --- repository integration --------------------------------------------
    def test_template_samples_are_valid(self):
        text = (ROOT / validate.TASK_PACKET_DOC).read_text(encoding='utf-8')
        samples = validate.extract_packet_samples(text)
        self.assertGreaterEqual(len(samples), 2)
        for sample in samples:
            with self.subTest(sample=sample['name']):
                self.assertEqual(self.errors(sample['text']), [])

    def test_both_edition_templates_carry_every_field(self):
        for rel in (validate.TASK_PACKET_DOC, validate.ISSUE_TEMPLATE_DOC):
            text = (ROOT / rel).read_text(encoding='utf-8')
            for name in self.evidence_fields + self.structured:
                self.assertIn(f'`{name}`', text, f'{rel} is missing `{name}`')

    def test_kit_validation_passes_on_this_repository(self):
        errors, sample_count = validate.validate_kit(ROOT)
        self.assertEqual(errors, [])
        self.assertEqual(sample_count, 2)

    def test_cli_task_packet_accepts_legal_and_rejects_broken_packet(self):
        legal = self.packet()
        broken = self.packet(rows=[self.row('AC-1', sha='c' * 40), self.row('AC-2')])
        with tempfile.TemporaryDirectory() as tmp:
            ok = Path(tmp) / 'ok.md'
            bad = Path(tmp) / 'bad.md'
            ok.write_text(legal, encoding='utf-8')
            bad.write_text(broken, encoding='utf-8')
            good = subprocess.run([sys.executable, str(SCRIPT), '--task-packet', str(ok)],
                                  capture_output=True, text=True)
            fail = subprocess.run([sys.executable, str(SCRIPT), '--task-packet', str(bad)],
                                  capture_output=True, text=True)
        self.assertEqual(good.returncode, 0, good.stdout + good.stderr)
        self.assertIn('Task packet validation passed', good.stdout)
        self.assertEqual(fail.returncode, 1, fail.stdout + fail.stderr)
        self.assertIn('does not match the declared evidence head SHA', fail.stdout)


class ResourceDeclarationTests(unittest.TestCase):
    """The optional `declared_resources` field: shape only, empty is never a failure."""

    def setUp(self):
        self.evidence_fields, self.status_values = canonical()
        self.structured = validate.canonical_packet_fields(
            (ROOT / validate.CORE_DOC).read_text(encoding='utf-8'))
        # Reuse the canonical packet builder instead of duplicating the layout.
        self.builder = TaskPacketMatrixTests('test_legal_packet_passes')
        self.builder.evidence_fields = self.evidence_fields
        self.builder.structured = self.structured

    def errors(self, text):
        return validate.validate_task_packet(text, self.evidence_fields, self.status_values,
                                             label='packet', structured_fields=self.structured)

    def test_absent_and_empty_declarations_are_both_legal(self):
        self.assertEqual(self.errors(self.builder.packet()), [])                 # field absent
        self.assertEqual(self.errors(self.builder.packet(resources='')), [])     # field present, empty
        self.assertEqual(self.errors(self.builder.packet(resources='   ')), [])

    def test_well_formed_declaration_passes(self):
        value = 'db:test/mysql-main:exclusive,svc:build/win-01:shared:600,vol:data.1/0:shared'
        self.assertEqual(self.errors(self.builder.packet(resources=f'`{value}`')), [])

    def test_malformed_entries_are_reported(self):
        cases = {
            'db:test/main': 'mode shared or exclusive',
            'db:test/main:write': 'mode shared or exclusive',
            'DB:test/main:shared': 'mode shared or exclusive',
            'db:test/main:exclusive:0': 'mode shared or exclusive',
            'db:test main:shared': 'mode shared or exclusive',
            'db:test/*:shared': 'mode shared or exclusive',
            'db:test/../main:shared': 'empty or dots-only path segment',
            'db:test//main:shared': 'empty or dots-only path segment',
        }
        for value, needle in cases.items():
            with self.subTest(value=value):
                errors = self.errors(self.builder.packet(resources=value))
                self.assertTrue(any(needle in e for e in errors), errors)

    def test_trailing_comma_and_duplicates_are_reported(self):
        errors = self.errors(self.builder.packet(resources='db:a:shared,'))
        self.assertTrue(any('empty entry' in e for e in errors), errors)
        errors = self.errors(self.builder.packet(resources='db:a:shared,db:a:exclusive'))
        self.assertTrue(any('declares db:a more than once' in e for e in errors), errors)

    def test_templates_document_the_optional_fields(self):
        packet = (ROOT / validate.TASK_PACKET_DOC).read_text(encoding='utf-8')
        issue = (ROOT / validate.ISSUE_TEMPLATE_DOC).read_text(encoding='utf-8')
        self.assertIn(f'`{validate.RESOURCE_FIELD}`', packet)
        self.assertIn(f'`{validate.LOCKED_RESOURCE_FIELD}`', issue)
        self.assertIn('optional', packet.lower())
        # A filled-in sample must stay readable by the same validator.
        filled = self.builder.packet(resources='db:test/main:exclusive')
        self.assertEqual(validate.resource_declaration_errors(filled, 'packet'), [])

    def test_cli_rejects_a_broken_resource_declaration(self):
        broken = self.builder.packet(resources='db:Test main:write')
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'bad.md'
            path.write_text(broken, encoding='utf-8')
            result = subprocess.run([sys.executable, str(SCRIPT), '--task-packet', str(path)],
                                    capture_output=True, text=True)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn('declared_resources', result.stdout)


class PlanLayerSplitTests(unittest.TestCase):
    """PLAN.md carries the design goals; phases and task blocks live in a docs plan."""

    def test_implementation_plan_template_is_in_the_release_manifest(self):
        self.assertIn('templates/implementation-plan.md', validate.REQUIRED)
        self.assertTrue((ROOT / 'templates' / 'implementation-plan.md').is_file())

    def test_design_template_points_to_the_separate_phase_plan(self):
        text = (ROOT / 'templates' / 'plan.md').read_text(encoding='utf-8')
        self.assertIn('templates/implementation-plan.md', text)
        for needle in ('Allowed paths', 'Depends on', 'AC-1'):
            self.assertNotIn(needle, text,
                             f'templates/plan.md must not carry the task block field {needle!r}')

    def test_legacy_root_plan_is_rejected_with_migration_hint(self):
        """Since 1.4 the design-goal authority is docs/PLAN.md; a root PLAN.md
        means two competing authorities, so validation fails closed with the
        exact migration command instead of silently accepting the old layout."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # A minimal tree: only the legacy file matters for this check.
            (root / 'PLAN.md').write_text('# legacy design goals\n', encoding='utf-8')
            errors, _ = validate.validate_kit(root)
            self.assertTrue(any('legacy root PLAN.md' in e and 'git mv PLAN.md docs/PLAN.md' in e
                                for e in errors), errors)

    def test_phase_plan_template_carries_phases_and_task_blocks(self):
        text = (ROOT / 'templates' / 'implementation-plan.md').read_text(encoding='utf-8')
        for needle in ('Phase', 'Goal', 'Allowed paths', 'Depends on', 'AC-1',
                       '当前状态', '维护规则'):
            self.assertIn(needle, text)

    @unittest.skipUnless((ROOT / 'docs').is_dir(), 'repository-only docs are not shipped')
    def test_documented_required_file_count_matches_the_manifest(self):
        readme_path = ROOT / 'docs' / 'README.md'
        if not readme_path.is_file():
            self.skipTest('docs/README.md is repository-only and absent inside a release package')
        readme = readme_path.read_text(encoding='utf-8')
        numbers = set(re.findall(r'(\d+)\s*项必需文件', readme))
        numbers |= set(re.findall(r'(\d+)\s*required files', readme))
        self.assertEqual(numbers, {str(len(validate.REQUIRED))})


class AgentSelectionAssetTests(unittest.TestCase):
    """Phase D S1 / S2 / S3 / S4 ship their modules and tests.

    Every module is pure standard library and reads no ``docs/`` file, so it
    can be REQUIRED (and therefore packaged) rather than repository-only. S3
    may import ``urllib`` only in the optional online adapter; the role
    selector and the S4 feedback store stay offline.
    """

    FILES = (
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
        'tests/agent_selection/__init__.py',
        'tests/agent_selection/test_scope.py',
        'tests/agent_selection/test_local_store.py',
        'tests/agent_selection/support.py',
        'tests/agent_selection/test_runtime_adapter.py',
        'tests/agent_selection/test_discovery.py',
        'tests/agent_selection/test_roles.py',
        'tests/agent_selection/test_model_selection.py',
        'tests/agent_selection/test_feedback.py',
        'tests/agent_selection/model_sources/__init__.py',
        'tests/agent_selection/model_sources/fixtures.py',
        'tests/agent_selection/model_sources/test_snapshot.py',
        'tests/agent_selection/model_sources/test_artificial_analysis.py',
    )

    def test_scope_and_store_are_required_and_present(self):
        for rel in self.FILES:
            with self.subTest(rel=rel):
                self.assertIn(rel, validate.REQUIRED)
                self.assertTrue((ROOT / rel).is_file(), f'{rel} is missing')
                self.assertNotIn('docs', Path(rel).parts)

    def test_modules_import_with_only_the_standard_library(self):
        if str(ROOT) not in sys.path:
            sys.path.insert(0, str(ROOT))
        from scripts.agent_selection import local_store, scope
        self.assertEqual(scope.NAMESPACE_ENV, 'AGENTORCH_SCOPE_ID')
        self.assertTrue(scope.RUNTIME_SESSION_ENV_VARS)
        self.assertEqual(len(local_store.DOCUMENTS), 6)
        for name in local_store.DOCUMENTS:
            self.assertTrue(name.endswith('.md'), name)

    def test_role_matching_modules_stay_offline_and_outside_the_state_machine(self):
        if str(ROOT) not in sys.path:
            sys.path.insert(0, str(ROOT))
        from scripts.agent_selection import discovery, roles, runtime_adapter
        for module in (runtime_adapter, discovery, roles):
            source = Path(module.__file__).read_text(encoding='utf-8')
            for forbidden in ('import urllib', 'import http', 'requests.',
                              'import socket', 'scripts.orchestrator'):
                self.assertNotIn(forbidden, source, f'{module.__name__}: '
                                 f'{forbidden} is outside this task')
        self.assertEqual(runtime_adapter.GATING_CAPABILITIES,
                         ('C1', 'C2', 'C3', 'C4'))
        self.assertEqual(roles.ROLES, ('master', 'execution', 'reviewer'))

    def test_model_source_and_selection_modules_are_required(self):
        if str(ROOT) not in sys.path:
            sys.path.insert(0, str(ROOT))
        from scripts.agent_selection import model_selection
        from scripts.agent_selection.model_sources import (
            artificial_analysis, snapshot)
        self.assertIn('scripts/agent_selection/model_selection.py',
                      validate.REQUIRED)
        self.assertIn('scripts/agent_selection/model_sources/snapshot.py',
                      validate.REQUIRED)
        self.assertIn(
            'scripts/agent_selection/model_sources/artificial_analysis.py',
            validate.REQUIRED)
        self.assertEqual(artificial_analysis.DEFAULT_API_KEY_ENV,
                         'ARTIFICIAL_ANALYSIS_API_KEY')
        self.assertEqual(artificial_analysis.SOURCE_ID,
                         'artificial-analysis')
        for module in (model_selection, snapshot):
            source = Path(module.__file__).read_text(encoding='utf-8')
            for forbidden in ('import urllib', 'import http', 'requests.',
                              'import socket', 'scripts.orchestrator'):
                self.assertNotIn(forbidden, source, f'{module.__name__}: '
                                 f'{forbidden} is outside the offline selector')
        adapter_source = Path(
            artificial_analysis.__file__).read_text(encoding='utf-8')
        self.assertIn('urllib.request', adapter_source)
        for forbidden in ('requests.', 'httpx', 'aiohttp', 'urllib3'):
            self.assertNotIn(forbidden, adapter_source,
                             'the adapter must stay standard-library only')
        self.assertIn('select_roles', Path(
            model_selection.__file__).read_text(encoding='utf-8'))

    def test_feedback_module_is_required_and_stays_advisory(self):
        if str(ROOT) not in sys.path:
            sys.path.insert(0, str(ROOT))
        from scripts.agent_selection import feedback, local_store, roles
        self.assertIn('scripts/agent_selection/feedback.py', validate.REQUIRED)
        self.assertIn('tests/agent_selection/test_feedback.py', validate.REQUIRED)
        self.assertIn(feedback.FEEDBACK_DOCUMENT, local_store.DOCUMENTS)
        self.assertEqual(set(feedback.METRICS_BY_ROLE), set(roles.ROLES))
        self.assertEqual(feedback.EVIDENCE_KINDS[0], 'task_record')
        for kind in ('chat_memory', 'self_assessment', 'merge_record', 'ci_result'):
            self.assertIn(kind, feedback.INSUFFICIENT_EVIDENCE_KINDS)
        source = Path(feedback.__file__).read_text(encoding='utf-8')
        self.assertIn('applied_automatically', source)
        self.assertIn('changes_configuration', source)
        for forbidden in ('import urllib', 'import http', 'requests.',
                          'import socket', 'scripts.orchestrator'):
            self.assertNotIn(forbidden, source, f'{feedback.__name__}: '
                             f'{forbidden} is outside the offline feedback store')

    def test_end_to_end_selection_test_ships_and_is_registered(self):
        """S5's composed regression runs inside the release package too."""
        self.assertIn('tests/agent_selection/test_e2e.py', validate.REQUIRED)
        self.assertIn('scripts/run_delivery_scenarios.py', validate.REQUIRED)
        package = ROOT / 'tests' / 'agent_selection' / '__init__.py'
        self.assertIn("'test_e2e'", package.read_text(encoding='utf-8'))

    def test_scenario_registry_declares_the_agent_selection_group(self):
        """The S5 scenarios are registered as their own group with both kinds."""
        if str(ROOT) not in sys.path:
            sys.path.insert(0, str(ROOT))
        import importlib.util
        spec = importlib.util.spec_from_file_location(
            's5_scenario_registry',
            ROOT / 'scripts' / 'run_delivery_scenarios.py')
        module = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = module
        spec.loader.exec_module(module)
        group = [item for item in module.SCENARIOS if item.group == 'E']
        self.assertGreaterEqual(len(group), 13)
        self.assertTrue(any(item.kind == 'positive' for item in group))
        self.assertTrue(any(item.kind == 'negative' for item in group))
        self.assertIn('E', module.GROUPS)


class ContractTemplateTests(unittest.TestCase):
    """The reusable contract templates are structure-checked, not trusted.

    A deleted heading silently removes a question nobody will then answer, so a
    missing section must fail validation instead of yielding a shorter document.
    """

    NEW_TEMPLATES = ('templates/milestone-audit.md', 'templates/contract-decision-log.md')

    def copy_templates(self, root):
        """A throwaway root holding the real contract templates."""
        (root / 'templates').mkdir()
        for rel in validate.TEMPLATE_SECTIONS:
            (root / rel).write_text((ROOT / rel).read_text(encoding='utf-8'), encoding='utf-8')

    def test_new_templates_are_required_and_present(self):
        for rel in self.NEW_TEMPLATES:
            self.assertIn(rel, validate.REQUIRED)
            self.assertTrue((ROOT / rel).is_file(), f'{rel} is missing')

    def test_repository_templates_are_structurally_complete(self):
        self.assertEqual(validate.template_structure_errors(ROOT), [])

    def test_kit_validation_covers_the_templates(self):
        errors, _ = validate.validate_kit(ROOT)
        self.assertEqual(errors, [])

    def test_missing_section_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.copy_templates(root)
            target = root / 'templates' / 'milestone-audit.md'
            text = target.read_text(encoding='utf-8')
            self.assertIn('## 7. Recoverability', text)
            target.write_text(text.replace('## 7. Recoverability', '## Restart notes'),
                              encoding='utf-8')
            errors = validate.template_structure_errors(root)
        self.assertTrue(
            any('templates/milestone-audit.md is missing required section: Recoverability' in e
                for e in errors), errors)

    def test_missing_template_file_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'templates').mkdir()
            errors = validate.template_structure_errors(root)
            kit_errors, _ = validate.validate_kit(root)
        for rel in validate.TEMPLATE_SECTIONS:
            self.assertTrue(any(f'missing required template: {rel}' in e for e in errors), errors)
        for rel in self.NEW_TEMPLATES:
            self.assertTrue(any(f'missing required file: {rel}' in e for e in kit_errors), kit_errors)

    def test_broken_relative_link_inside_a_template_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.copy_templates(root)
            target = root / 'templates' / 'design.md'
            target.write_text(target.read_text(encoding='utf-8')
                              + '\nSee [missing decision](does-not-exist.md).\n', encoding='utf-8')
            errors = validate.template_structure_errors(root)
        self.assertTrue(any('templates/design.md: broken relative link: does-not-exist.md' in e
                            for e in errors), errors)

    def test_design_contract_states_freeze_is_not_permanent(self):
        text = (ROOT / 'templates' / 'design.md').read_text(encoding='utf-8')
        self.assertIn('not permanence', text)
        self.assertIn('contract-decision-log.md', text)
        for needle in ('N/A: <reason>', 'kit/orchestration.md'):
            self.assertIn(needle, text)

    def test_templates_reference_instead_of_restating_the_core_contract(self):
        for rel in ('templates/design.md', 'templates/milestone-audit.md'):
            text = (ROOT / rel).read_text(encoding='utf-8')
            self.assertIn('kit/orchestration.md', text)
            for state in ('DISPATCHED', 'MASTER_REVIEW', 'APPROVED', 'VERIFIED'):
                self.assertNotIn(state, text, f'{rel} must not copy the task lifecycle')

    def test_milestone_audit_keeps_the_verdict_classes_apart(self):
        text = (ROOT / 'templates' / 'milestone-audit.md').read_text(encoding='utf-8')
        for needle in ('BLOCKING', 'NON_BLOCKING_HARDENING', 'OPTIONAL',
                       'NEEDS_HUMAN_DECISION', 'N/A: <reason>'):
            self.assertIn(needle, text)
        self.assertIn('must not be marked complete', text)

    def test_decision_log_separates_frozen_open_and_revisitable(self):
        text = (ROOT / 'templates' / 'contract-decision-log.md').read_text(encoding='utf-8')
        for status in ('`OPEN`', '`FROZEN`', '`REVISITABLE`', '`SUPERSEDED`'):
            self.assertIn(status, text)
        for column in ('Decider', 'Affected tasks', 'Before', 'After', 'Rationale', 'Evidence'):
            self.assertIn(column, text)

    @unittest.skipUnless((ROOT / 'docs' / 'README.md').is_file(),
                         'docs/README.md is repository-only and absent inside a release package')
    def test_readme_and_acceptance_programme_point_at_the_templates(self):
        readme = (ROOT / 'docs' / 'README.md').read_text(encoding='utf-8')
        for rel in ('templates/design.md', 'templates/contract-decision-log.md',
                    'templates/milestone-audit.md'):
            self.assertIn(rel, readme)
        acceptance = (ROOT / 'kit/orchestration.md').read_text(encoding='utf-8')
        for rel in ('templates/milestone-audit.md', 'templates/contract-decision-log.md'):
            self.assertIn(rel, acceptance)


class CapabilityAndMetricsTemplateTests(unittest.TestCase):
    """The capability register and the metric definitions are contracts too.

    A dropped capability row silently claims a capability nobody probed; a
    dropped metric column leaves the start / end event, timezone, exclusion or
    missing-data rule undefined. Both fail validation instead of yielding a
    shorter document that still looks authoritative.
    """

    CAPABILITY = 'templates/runtime-capability.md'
    METRICS = 'templates/metrics.md'

    def test_templates_are_required_and_present(self):
        for rel in (self.CAPABILITY, self.METRICS):
            self.assertIn(rel, validate.REQUIRED)
            self.assertTrue((ROOT / rel).is_file(), f'{rel} is missing')

    def test_kit_validation_covers_both_templates(self):
        self.assertEqual(validate.template_structure_errors(ROOT), [])
        errors, _ = validate.validate_kit(ROOT)
        self.assertEqual(errors, [])

    def test_capability_template_covers_the_contract_and_the_fine_boundaries(self):
        text = (ROOT / self.CAPABILITY).read_text(encoding='utf-8')
        for capability in ('| C1 |', '| C2 |', '| C3 |', '| C4 |', '| C5 |', '| C6 |', '| C7 |'):
            self.assertIn(capability, text)
        for needle in ('UNKNOWN', 're-probe', 'spawned-subagent', 'manual-handoff',
                       'Probe date (UTC)', 'evidence_ref', 'Limits'):
            self.assertIn(needle, text)
        # A record must not become a permission grant or a second definition of C1-C4.
        self.assertIn('not a permission grant', text)
        self.assertIn('kit/orchestration.md', text)

    def test_capability_template_refuses_a_stale_pass(self):
        text = (ROOT / self.CAPABILITY).read_text(encoding='utf-8')
        self.assertIn('Downgrade a verdict to `UNKNOWN`', text)
        self.assertIn('never unlocks the sub-agent path', text)

    def test_metrics_template_defines_seven_metrics_with_precise_columns(self):
        text = (ROOT / self.METRICS).read_text(encoding='utf-8')
        header = next(line for line in text.splitlines() if line.startswith('| ID | Metric'))
        for column in ('Start event', 'End event', 'Timezone', 'Exclusions',
                       'Missing handling'):
            self.assertIn(column, header)
        for mid in ('**M1**', '**M2**', '**M3**', '**M4**', '**M5**', '**M6**', '**M7**'):
            self.assertIn(mid, text)

    def test_metrics_template_forbids_context_free_ranking(self):
        text = (ROOT / self.METRICS).read_text(encoding='utf-8')
        self.assertIn('No context-free ranking', text)
        self.assertIn('sample size', text)
        self.assertIn('Missing is not zero', text)

    def test_metrics_gold_sample_is_valid_json_and_covers_every_case(self):
        text = (ROOT / self.METRICS).read_text(encoding='utf-8')
        start = text.index('```metrics-sample') + len('```metrics-sample')
        end = text.index('```', start)
        payload = json.loads(text[start:end])
        self.assertEqual(len(payload['tasks']), 9)
        statuses = {event.get('to_status') for event in payload['events']}
        for terminal in ('VERIFIED', 'FAILED', 'CANCELED', 'BLOCKED', 'MERGED', 'APPROVED'):
            self.assertIn(terminal, statuses)

    def test_missing_section_in_either_template_is_reported(self):
        cases = ((self.METRICS, '## Gold sample', '## Sample notes'),
                 (self.CAPABILITY, '## UNKNOWN and re-probe', '## Re-probe notes'))
        for rel, old, new in cases:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                self.copy_templates(root)
                target = root / rel
                text = target.read_text(encoding='utf-8')
                self.assertIn(old, text)
                target.write_text(text.replace(old, new), encoding='utf-8')
                errors = validate.template_structure_errors(root)
            expected = f'{rel} is missing required section: {"Gold sample" if "Gold" in old else "UNKNOWN and re-probe"}'
            self.assertTrue(any(expected in error for error in errors), errors)

    @unittest.skipUnless((ROOT / 'docs' / 'README.md').is_file(),
                         'docs/README.md is repository-only and absent inside a release package')
    def test_readme_and_acceptance_point_at_the_new_artifacts(self):
        readme = (ROOT / 'docs' / 'README.md').read_text(encoding='utf-8')
        for rel in (self.CAPABILITY, self.METRICS, 'scripts/report_metrics.py'):
            self.assertIn(rel, readme)
        acceptance = (ROOT / 'kit/orchestration.md').read_text(encoding='utf-8')
        for rel in (self.CAPABILITY, self.METRICS):
            self.assertIn(rel, acceptance)

    def copy_templates(self, root):
        (root / 'templates').mkdir()
        for rel in validate.TEMPLATE_SECTIONS:
            (root / rel).write_text((ROOT / rel).read_text(encoding='utf-8'), encoding='utf-8')


class AuditConclusionTests(unittest.TestCase):
    """A filled audit may only be read as a closeout when no verdict forbids it.

    The four verdict classes come from templates/milestone-audit.md; this check
    only reads the classification back, it never judges whether a verdict is
    justified.
    """

    HEADER = '| 检查项 | verdict | 依据 |\n|---|---|---|\n'

    def audit(self, rows):
        return validate.audit_conclusion_errors('## 阶段审计结论\n\n' + self.HEADER + rows)

    def test_clean_closeout_passes(self):
        rows = ('| functional completeness | PASS | task 1, head aaaa |\n'
                '| residual items | NON_BLOCKING_HARDENING | tracked |\n'
                '| performance baseline | OPTIONAL | not measured |\n'
                '| legacy data migration | NOT_APPLICABLE | N/A: no legacy data |\n')
        self.assertEqual(self.audit(rows), [])

    def test_blocking_forbids_the_closeout_claim(self):
        errors = self.audit('| permissions and security | BLOCKING | probe missing |\n')
        self.assertTrue(any('BLOCKING' in e and 'must not be' in e for e in errors), errors)

    def test_needs_human_decision_forbids_the_closeout_claim(self):
        errors = self.audit('| legacy data migration | NEEDS_HUMAN_DECISION | owner undecided |\n')
        self.assertTrue(any('NEEDS_HUMAN_DECISION' in e and 'must not be' in e for e in errors), errors)

    def test_not_run_is_not_counted_as_passing(self):
        errors = self.audit('| end-to-end path | NOT_RUN | environment missing |\n')
        self.assertTrue(any('not counted as passing' in e for e in errors), errors)

    def test_unknown_verdict_is_rejected(self):
        errors = self.audit('| recoverability | LOOKS_FINE | trust me |\n')
        self.assertTrue(any('unknown verdict' in e for e in errors), errors)

    def test_table_without_verdict_rows_is_rejected(self):
        errors = validate.audit_conclusion_errors('## 阶段审计结论\n\n全部通过。\n')
        self.assertTrue(any('no readable verdict rows' in e for e in errors), errors)


class DeliveryScenarioIntegrationTests(unittest.TestCase):
    """The scenario runner and its catalogue must be part of the kit's own checks."""

    RUNNER = 'scripts/run_delivery_scenarios.py'
    RUNNER_TEST = 'tests/test_run_delivery_scenarios.py'
    SCENARIO_DOC = 'docs/testing/delivery-regression-scenarios.md'

    def test_runner_and_its_test_ship_with_the_kit(self):
        self.assertIn(self.RUNNER, validate.REQUIRED)
        self.assertIn(self.RUNNER_TEST, validate.REQUIRED)
        for rel in (self.RUNNER, self.RUNNER_TEST):
            self.assertTrue((ROOT / rel).is_file(), f'{rel} is missing')

    @unittest.skipUnless((ROOT / 'docs').is_dir(), 'repository-only docs are not shipped')
    def test_scenario_document_is_a_repository_only_requirement(self):
        # It cannot be in REQUIRED: build_release.py allows exactly one docs/
        # path (the core contract) into the package, so shipping this file
        # would fail the release self-check.
        self.assertIn(self.SCENARIO_DOC, validate.REQUIRED_DOCS)
        self.assertNotIn(self.SCENARIO_DOC, validate.REQUIRED)

    @unittest.skipUnless((ROOT / 'docs' / 'upgrade.md').is_file(),
                         'upstream document structure is only checked in an upstream checkout')
    def test_scenario_document_is_structurally_complete(self):
        self.assertEqual(validate.required_doc_errors(ROOT), [])

    def test_missing_scenario_document_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'docs').mkdir()
            # docs/upgrade.md is the upstream marker: without it the tree is a
            # downstream project and only PROJECT.md / PLAN.md are required.
            (root / validate.UPSTREAM_MARKER_DOC).write_text(
                '# upgrade\n\n## 升级\n\nx\n', encoding='utf-8')
            errors = validate.required_doc_errors(root)
        self.assertTrue(any(f'missing required document: {self.SCENARIO_DOC}' in e
                            for e in errors), errors)

    def test_document_without_a_required_section_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / validate.UPSTREAM_MARKER_DOC).parent.mkdir(parents=True)
            (root / validate.UPSTREAM_MARKER_DOC).write_text(
                '# upgrade\n\n## 升级\n\nx\n', encoding='utf-8')
            target = root / self.SCENARIO_DOC
            target.parent.mkdir(parents=True)
            target.write_text('# Scenarios\n\n## 场景矩阵\n\nno other section\n', encoding='utf-8')
            errors = validate.required_doc_errors(root)
        self.assertTrue(any('is missing required section' in e for e in errors), errors)

    def test_document_check_is_skipped_inside_a_release_package(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(validate.required_doc_errors(Path(tmp)), [])

    @unittest.skipUnless((ROOT / 'docs' / 'README.md').is_file(),
                         'docs/README.md is repository-only and absent inside a release package')
    def test_readme_and_acceptance_point_at_the_scenario_runner(self):
        readme = (ROOT / 'docs' / 'README.md').read_text(encoding='utf-8')
        acceptance = (ROOT / 'kit/orchestration.md').read_text(encoding='utf-8')
        self.assertIn(self.RUNNER, readme)
        self.assertIn(self.RUNNER, acceptance)
        self.assertIn(self.SCENARIO_DOC, readme)


class TreeModeTests(unittest.TestCase):
    """validate_kit has to work in all three trees it can be pointed at.

    - `package`: a pristine release package. Its `docs/` holds nothing but the
      shipped files of REQUIRED (currently none: the bridge package ships no
      `docs/` file and keeps the contract at `kit/orchestration.md`).
    - `downstream`: a project that unzipped the kit and filled in its own
      `docs/PROJECT.md` + `docs/PLAN.md`; the project config is the marker.
    - `upstream`: this repository, where `docs/upgrade.md` exists.

    Downstream mode drops exactly one thing: the manifest *hash* comparison.
    Structure, categories, path legality, the REQUIRED set and missing files stay
    errors in every mode, and `check_drift.py` keeps reporting the byte drift.
    """

    PROJECT_DOC = '# docs/PROJECT.md\n\n- `edition`：`github`\n'
    PLAN_DOC = '# PLAN\n\n## 设计目标\n\nx\n'
    UPGRADE_DOC = '# upgrade\n\n## 升级\n\nx\n'
    SUITE = 'Agent-Orchestration Starter Kit'
    FORMAT = '1.6'

    # --- fixture builders ---------------------------------------------------
    def downstream_docs(self, root):
        (root / 'docs').mkdir(parents=True, exist_ok=True)
        (root / 'docs' / 'PROJECT.md').write_text(self.PROJECT_DOC, encoding='utf-8')
        (root / 'docs' / 'PLAN.md').write_text(self.PLAN_DOC, encoding='utf-8')

    def kit_tree(self, root, docs='downstream'):
        """Every REQUIRED file, so the manifest checks can be complete.

        Only the shipped file set is copied (no docs/, release/ or .git), which
        is what a release package contains; `docs` then adds the tree-specific
        documents.
        """
        for rel in validate.REQUIRED:
            target = root / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / rel, target)
        if docs == 'downstream':
            self.downstream_docs(root)
        elif docs == 'upstream':
            (root / 'docs').mkdir(parents=True, exist_ok=True)
            (root / validate.UPSTREAM_MARKER_DOC).write_text(self.UPGRADE_DOC, encoding='utf-8')
        return root

    def emit_manifest(self, root, paths=None):
        paths = list(validate.REQUIRED) if paths is None else list(paths)
        packed = {rel: (root / rel).read_bytes() for rel in paths}
        manifest = drift.build_manifest(packed, self.SUITE, self.FORMAT)
        (root / validate.MANIFEST_DOC).write_text(
            drift.dumps_manifest(manifest), encoding='utf-8')
        return manifest

    def read_manifest(self, root):
        return json.loads((root / validate.MANIFEST_DOC).read_text(encoding='utf-8'))

    def write_manifest(self, root, manifest):
        (root / validate.MANIFEST_DOC).write_text(
            drift.dumps_manifest(manifest), encoding='utf-8')

    # --- document set -------------------------------------------------------
    def test_document_sets_partition_the_union(self):
        self.assertEqual(set(validate.REQUIRED_DOCS),
                         set(validate.PROJECT_DOCS) | set(validate.UPSTREAM_DOCS))
        self.assertEqual(set(validate.PROJECT_DOCS) & set(validate.UPSTREAM_DOCS), set())
        self.assertEqual(set(validate.PROJECT_DOCS),
                         {'docs/PROJECT.md', 'docs/PLAN.md'})
        self.assertIn(validate.UPSTREAM_MARKER_DOC, validate.UPSTREAM_DOCS)

    def test_pristine_package_skips_repository_documents(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.assertEqual(validate.tree_mode(root), validate.TREE_PACKAGE)
            self.assertEqual(validate.required_doc_errors(root), [])

    def test_package_may_carry_the_core_contract(self):
        # This bridge release ships the contract at kit/ and ships no docs/
        # file. A tree with only that contract is still a package.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / validate.CORE_DOC
            target.parent.mkdir(parents=True)
            target.write_text('# contract\n', encoding='utf-8')
            self.assertEqual(validate.tree_mode(root), validate.TREE_PACKAGE)
            self.assertEqual(validate.required_doc_errors(root), [])

    def test_docs_tree_beyond_the_shipped_set_is_downstream(self):
        # A project that lost docs/PROJECT.md must not silently fall back to
        # "package" and skip the document checks.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'docs').mkdir()
            (root / 'docs' / 'notes.md').write_text('# project notes\n', encoding='utf-8')
            self.assertEqual(validate.tree_mode(root), validate.TREE_DOWNSTREAM)
            errors = validate.required_doc_errors(root)
            self.assertIn('missing required document: docs/PROJECT.md', errors)

    def test_retired_local_edition_directory_is_rejected(self):
        """The `editions/local` guard must fail closed on a real tree (F6).

        The clean kit tree passes; adding the retired directory (empty, then with
        a file inside) must fail with the guard message, so a release can never
        silently carry a second, unsupported carrier.
        """
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp), docs='downstream')
            self.emit_manifest(root)
            errors, _ = validate.validate_kit(root)
            self.assertEqual([e for e in errors if 'editions/local' in e], [],
                             'the clean tree tripped the retirement guard')
            (root / 'editions' / 'local').mkdir()
            errors, _ = validate.validate_kit(root)
            self.assertTrue(any('retired edition directory must be removed: editions/local' in e
                                for e in errors), errors)
            (root / 'editions' / 'local' / 'master.md').write_text('# local\n', encoding='utf-8')
            errors, _ = validate.validate_kit(root)
        self.assertTrue(any('retired edition directory must be removed: editions/local' in e
                            for e in errors), errors)

    def test_shipped_github_edition_file_set_is_exact(self):
        """A missing or unexpected file under `editions/github` is an error."""
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp), docs='downstream')
            self.emit_manifest(root)
            self.assertEqual(validate.validate_kit(root)[0], [],
                             'the pristine kit tree must validate cleanly')
            (root / 'editions' / 'github' / 'stray.md').write_text('# stray\n', encoding='utf-8')
            errors, _ = validate.validate_kit(root)
        self.assertTrue(any('editions/github contains unexpected file: stray.md' in e
                            for e in errors), errors)

    def test_only_the_contract_ships_from_docs(self):
        shipped = [rel for rel in validate.REQUIRED if 'docs' in Path(rel).parts]
        self.assertEqual(shipped, [])
        self.assertEqual(validate.CORE_DOC, 'kit/orchestration.md')
        self.assertIn(validate.CORE_DOC, validate.REQUIRED)

    def test_downstream_tree_only_requires_project_and_plan(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.downstream_docs(root)
            self.assertEqual(validate.tree_mode(root), validate.TREE_DOWNSTREAM)
            self.assertEqual(validate.required_doc_errors(root), [])

    def test_downstream_tree_reports_a_missing_project_or_plan(self):
        for rel in ('docs/PROJECT.md', 'docs/PLAN.md'):
            with self.subTest(missing=rel), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                self.downstream_docs(root)
                (root / rel).unlink()
                errors = validate.required_doc_errors(root)
                self.assertIn(f'missing required document: {rel}', errors)

    def test_downstream_plan_still_needs_the_design_goal_section(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.downstream_docs(root)
            (root / 'docs' / 'PLAN.md').write_text('# PLAN\n\nno goals here\n', encoding='utf-8')
            errors = validate.required_doc_errors(root)
        self.assertIn('docs/PLAN.md is missing required section: 设计目标', errors)

    def test_upstream_tree_requires_every_document(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'docs').mkdir()
            (root / validate.UPSTREAM_MARKER_DOC).write_text(self.UPGRADE_DOC, encoding='utf-8')
            self.assertEqual(validate.tree_mode(root), validate.TREE_UPSTREAM)
            errors = validate.required_doc_errors(root)
        for rel in validate.UPSTREAM_DOCS:
            if rel == validate.UPSTREAM_MARKER_DOC:
                continue
            self.assertTrue(any(f'missing required document: {rel}' in e for e in errors), errors)

    def test_downstream_tree_passes_the_whole_validator(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp))
            self.emit_manifest(root)
            errors, _ = validate.validate_kit(root)
        self.assertEqual(errors, [])

    # --- manifest strictness ------------------------------------------------
    def test_manifest_helper_scan_errors_are_returned_and_never_authorize_drift(self):
        import errno, os
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp), docs='package')
            # The bridge package ships no docs/ file. tree_mode still walks a
            # docs/ directory when one is present; one entry makes the iterate
            # phase raise, which is what this assertion covers.
            (root / 'docs').mkdir()
            (root / 'docs' / 'marker').write_text('x\n', encoding='utf-8')
            self.emit_manifest(root)
            (root / 'AGENTS.md').write_text('# tampered\n', encoding='utf-8')
            real_scandir = os.scandir

            class Broken:
                def __init__(self, iterator, code):
                    self.iterator, self.code, self.count = iterator, code, 0
                def __enter__(self):
                    self.iterator.__enter__()
                    return self
                def __exit__(self, *args):
                    return self.iterator.__exit__(*args)
                def __iter__(self):
                    return self
                def __next__(self):
                    if self.count:
                        raise OSError(self.code, 'synthetic-private', str(root / 'docs'))
                    self.count += 1
                    return next(self.iterator)

            for code in (errno.EACCES, errno.EIO):
                for phase in ('open', 'iterate'):
                    for with_list in (False, True):
                        with self.subTest(code=code, phase=phase, with_list=with_list):
                            def scan(path):
                                if Path(path) == root / 'docs':
                                    if phase == 'open':
                                        raise OSError(code, 'synthetic-private', str(path))
                                    return Broken(real_scandir(path), code)
                                return real_scandir(path)
                            external = []
                            with patch.object(os, 'scandir', side_effect=scan):
                                errors = (validate.check_release_manifest(root, external) if with_list
                                          else validate.check_release_manifest(root))
                            self.assertTrue(any('cannot enumerate docs' in e and
                                                f'errno {code}' in e for e in errors), errors)
                            self.assertNotIn(tmp, '\n'.join(errors))
                            self.assertNotIn('synthetic-private', '\n'.join(errors))
                            if with_list:
                                self.assertTrue(any('cannot enumerate docs' in e for e in external), external)

    def test_downstream_manifest_ignores_local_byte_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp))
            self.emit_manifest(root)
            (root / 'AGENTS.md').write_text('# locally edited contract\n', encoding='utf-8')
            self.assertEqual(validate.check_release_manifest(root), [])
            # AC-3 asks for the *whole* validator, not just the manifest check:
            # a downstream project that edits a core file must still be able to
            # run validate_kit end to end.
            errors, _ = validate.validate_kit(root)
            self.assertEqual(errors, [])
            # The drift tool is still the place that reports the local edit.
            manifest = self.read_manifest(root)
            self.assertTrue(any('sha256 does not match' in e
                                for e in drift.validate_manifest(root, manifest)))
            report = drift.diagnose(root)
        self.assertEqual(report['exit_code'], 2)
        self.assertIn('AGENTS.md', [item['path'] for item in report['findings']['modified']])

    def test_pristine_package_manifest_still_checks_hashes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp), docs='package')
            self.emit_manifest(root)
            (root / 'AGENTS.md').write_text('# tampered\n', encoding='utf-8')
            errors = validate.check_release_manifest(root)
        self.assertTrue(any('sha256 does not match' in e and 'AGENTS.md' in e
                            for e in errors), errors)

    def test_upstream_manifest_still_checks_hashes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp), docs='upstream')
            self.emit_manifest(root)
            (root / 'AGENTS.md').write_text('# tampered\n', encoding='utf-8')
            errors = validate.check_release_manifest(root)
        self.assertTrue(any('sha256 does not match' in e and 'AGENTS.md' in e
                            for e in errors), errors)

    def test_downstream_manifest_still_rejects_a_broken_contract(self):
        cases = {
            'missing entry': lambda root, manifest: self.write_manifest(
                root, {**manifest, 'files': manifest['files'][1:]}),
            'extra entry': lambda root, manifest: self.write_manifest(
                root, drift.build_manifest(
                    {rel: (root / rel).read_bytes()
                     for rel in list(validate.REQUIRED) + ['docs/PROJECT.md']},
                    self.SUITE, self.FORMAT)),
            'wrong category': lambda root, manifest: self.write_manifest(
                root, {**manifest, 'files': [
                    {**manifest['files'][0], 'category': 'template'}] + manifest['files'][1:]}),
            'broken structure': lambda root, manifest: self.write_manifest(
                root, {**manifest, 'generated_at': '2026-10-27T00:00:00Z'}),
        }
        needles = {
            'missing entry': 'does not list required file',
            'extra entry': 'lists a file that is not in REQUIRED',
            'wrong category': 'does not match the single classification rule',
            'broken structure': 'must not carry',
        }
        for name, mutate in cases.items():
            with self.subTest(case=name), tempfile.TemporaryDirectory() as tmp:
                root = self.kit_tree(Path(tmp))
                manifest = self.emit_manifest(root)
                mutate(root, manifest)
                errors = validate.check_release_manifest(root)
                self.assertTrue(any(needles[name] in e for e in errors), errors)

    def test_downstream_manifest_reports_a_listed_file_missing_on_disk(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.kit_tree(Path(tmp))
            self.emit_manifest(root)
            (root / 'editions' / 'github' / 'master.md').unlink()
            errors = validate.check_release_manifest(root)
        self.assertTrue(any('missing on disk' in e and 'editions/github/master.md' in e
                            for e in errors), errors)


class ShippedPathResidueTests(unittest.TestCase):
    """Every path the kit tells an Agent to read must exist with that exact case.

    Linux and macOS are case-sensitive, so a `MASTER.md` under `editions/<edition>/`
    is a dead end even though `master.md` sits right there. Historical prose (the
    "原 MASTER.md" headings, `docs/upgrade.md`, `release/README.md`) may keep the
    old names because it describes the past; shipped files may not.
    """

    # Exact bad paths, not a loose `MASTER.md` substring: the historical headings
    # and the "原 START-MASTER-*" section titles are legitimate. The needles are
    # assembled from parts so this guard's own source does not contain them —
    # the guard ships in the package and therefore scans itself too.
    BAD_PATHS = (
        'editions/<edition>/' + 'MASTER.md',
        'editions/<edition>/' + 'START-MASTER-',
        'templates/' + 'PLAN.md',
        'VERSION' + '.txt',
        'AGENT-' + 'ORCHESTRATION.md',
    )

    def test_shipped_files_do_not_point_at_renamed_paths(self):
        offenders = []
        for rel in validate.REQUIRED:
            path = ROOT / rel
            if not path.is_file():
                continue
            raw = path.read_bytes()
            if b'\x00' in raw:
                continue
            text = raw.decode('utf-8', errors='replace')
            for bad in self.BAD_PATHS:
                if bad in text:
                    offenders.append(f'{rel}: {bad}')
        self.assertEqual(offenders, [])

    def test_the_guard_would_catch_a_reintroduced_path(self):
        """A negative control: the scan is not vacuous."""
        sample = 'read `editions/<edition>/' + 'MASTER.md`\n'
        self.assertTrue(any(bad in sample for bad in self.BAD_PATHS))


class MarkdownLinkScanTests(unittest.TestCase):
    """Links inside code spans / fences are literal text, not live links.

    The image convention is taught by example (`![图](images/x.png)` inside
    backticks), so the scan must not report those as broken; a real link to a
    missing file is still flagged, and a link to a real binary (an image)
    resolves.
    """
    def test_code_spans_are_skipped_and_real_breaks_are_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'AGENTS.md').write_text(
                '# A\n\n用 `![图](images/x.png)` 引用；另有 [坏链](nope/missing.md)。\n',
                encoding='utf-8')
            errors, _ = validate.validate_kit(root)
            self.assertFalse(any('broken relative link: images/x.png' in e for e in errors), errors)
            self.assertTrue(any('broken relative link: nope/missing.md' in e for e in errors), errors)

    def test_image_links_to_real_binaries_resolve(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'docs' / 'images').mkdir(parents=True)
            (root / 'docs' / 'images' / 'a.png').write_bytes(b'\x89PNG\r\n\x1a\n')
            (root / 'docs' / 'PLAN.md').write_text('![图 1](images/a.png) 配图说明：架构总览。\n',
                                                   encoding='utf-8')
            errors, _ = validate.validate_kit(root)
            self.assertFalse(any('broken relative link' in e for e in errors), errors)


class VendoredTreeScanTests(unittest.TestCase):
    """Vendored dependency trees are not project documentation.

    A downstream checkout may keep a JavaScript plugin's `node_modules/` next
    to its own documents. Those third-party README files are not the project's
    governance surface, and their relative links do not resolve against the
    project, so the documentation scan must ignore them in both places it runs
    (the governance-concept text scan and the relative-link scan).
    """

    CONCEPTS = 'PLANNED DISPATCHED MASTER_REVIEW APPROVED VERIFIED NEEDS_HUMAN_DECISION'

    def test_node_modules_markdown_is_not_link_checked(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'AGENTS.md').write_text(f'# A\n\n{self.CONCEPTS}\n', encoding='utf-8')
            vendored = root / 'node_modules' / 'some-plugin'
            vendored.mkdir(parents=True)
            (vendored / 'README.md').write_text('[坏链](missing.md)\n', encoding='utf-8')

            errors, _ = validate.validate_kit(root)

            self.assertFalse(any('node_modules' in error for error in errors), errors)

    def test_project_documents_under_scripts_are_still_link_checked(self):
        # The vendored-tree exclusion must not widen into the directories the
        # link scan already covered: a downstream project may keep its own
        # Markdown under scripts/, and broken links there stay errors.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'AGENTS.md').write_text(f'# A\n\n{self.CONCEPTS}\n', encoding='utf-8')
            scripts = root / 'scripts'
            scripts.mkdir()
            (scripts / 'README.md').write_text('[坏链](missing.md)\n', encoding='utf-8')

            errors, _ = validate.validate_kit(root)

            # The validator renders the relative path in POSIX form on every
            # platform, so the expectation must not use the host separator.
            expected = 'scripts/README.md: broken relative link: missing.md'
            self.assertTrue(any(expected in error for error in errors), errors)

    def test_node_modules_markdown_cannot_supply_governance_concepts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'AGENTS.md').write_text('# A\n\nnothing here\n', encoding='utf-8')
            vendored = root / 'node_modules' / 'some-plugin'
            vendored.mkdir(parents=True)
            (vendored / 'README.md').write_text(f'{self.CONCEPTS}\n', encoding='utf-8')

            errors, _ = validate.validate_kit(root)

            self.assertTrue(
                any('missing expected governance concept: PLANNED' in error for error in errors),
                errors,
            )


MAP_HEADER = ('| 路径 | 用途 | 生命周期 | 分发 | 唯一职责 / 权威位置 |\n'
              '|---|---|---|---|---|\n')


def registration_map(rows, extra=''):
    """A minimal repository map body with registration rows and an exception section."""
    return ('# map\n\n'
            '## 2. 用途标签\n\n'
            '| 标签 | 含义 | 判断边界 |\n|---|---|---|\n'
            '| `authoritative` | x | y |\n'
            '| `reference` | x | y |\n'
            '| `implementation` | x | y |\n'
            '| `derived-local` | x | y |\n'
            '| `outdated` | x | y |\n'
            '| `mixed` | x | y |\n\n'
            '## 3. 顶层目录与根文件\n\n'
            + MAP_HEADER
            + '| [`docs/architecture/repository-map.md`](repository-map.md) | `authoritative` '
              '| `ACTIVE` | 仅仓库 | this file |\n'
            + rows + '\n'
            '## 9.4 例外登记\n\n'
            '- `derived-local`：`.local/` 与 `.orchestration/` 不入库、不打包；'
            '归档例外按 lifecycle §6.1 登记。\n'
            + extra)


class RepositoryMapTests(unittest.TestCase):
    """Every key file must be registered with a purpose, a lifecycle and a scope.

    Registration is by exact path, by directory prefix or by glob; source and
    test files are deliberately covered by their directory rows (lifecycle §4.4)
    so adding a normal source file never forces a map edit.
    """

    def tree(self, tmp, rows, files=('AGENTS.md',), extra=''):
        root = Path(tmp)
        for rel in files:
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('x\n', encoding='utf-8')
        target = root / validate.REPO_MAP_DOC
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(registration_map(rows, extra), encoding='utf-8')
        return root

    def test_the_map_of_this_tree_is_consistent(self):
        if not (ROOT / validate.REPO_MAP_DOC).is_file():
            # A release package carries no map; the gate must not invent one or
            # turn its absence into a failure (issue #154 AC-7 / AC-8).
            self.assertEqual(validate.documentation_consistency_errors(ROOT), [])
            return
        self.assertEqual(validate.repository_map_errors(ROOT), [])

    def test_every_key_file_in_this_tree_is_registered(self):
        path = ROOT / validate.REPO_MAP_DOC
        if not path.is_file():
            self.assertFalse((ROOT / 'docs' / 'architecture').is_dir())
            return
        rows = validate.map_registration_rows(path.read_text(encoding='utf-8'))
        self.assertTrue(rows)
        self.assertEqual(validate.repository_map_coverage_errors(ROOT, rows), [])

    def test_unregistered_new_file_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `ACTIVE` | 发行包 | x |\n',
                files=('AGENTS.md', 'docs/notes.md'))
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('docs/notes.md is not registered' in e for e in errors), errors)

    def test_directory_row_covers_the_files_below_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `ACTIVE` | 发行包 | x |\n'
                '| [`templates/`](../../templates/) | `reference` | `ACTIVE` | 发行包 | x |\n',
                files=('AGENTS.md', 'templates/task-packet.md'))
            self.assertEqual(validate.repository_map_errors(root), [])

    def test_mixed_container_row_does_not_cover_its_documents(self):
        # `docs/` is an index row (`mixed`), not coverage proof: every document
        # below it still has to be registered in the per-section tables.
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `ACTIVE` | 发行包 | x |\n'
                '| [`docs/`](../../docs/) | `mixed`（见 §4） | `ACTIVE` | 仅仓库 | x |\n',
                files=('AGENTS.md', 'docs/orchestration.md'))
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('docs/orchestration.md is not registered' in e for e in errors), errors)

    def test_registered_path_missing_on_disk_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `ACTIVE` | 发行包 | x |\n'
                '| [`docs/gone.md`](../gone.md) | `reference` | `ACTIVE` | 仅仓库 | x |\n')
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('docs/gone.md is registered but missing' in e for e in errors), errors)

    def test_unknown_purpose_tag_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `vendor` | `ACTIVE` | 发行包 | x |\n')
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('unknown purpose tag: vendor' in e for e in errors), errors)

    def test_unknown_lifecycle_state_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `DONE` | 发行包 | x |\n')
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('unknown lifecycle state: DONE' in e for e in errors), errors)

    def test_outdated_without_a_successor_or_explicit_decision_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `outdated` | `ACTIVE` | 仅仓库 | x |\n')
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('outdated without a successor or an explicit 无替代' in e
                            for e in errors), errors)

    def test_outdated_with_an_explicit_no_successor_decision_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `outdated` | `ACTIVE` | 仅仓库 '
                '| 无替代：Owner 决定不再维护，保留理由与退出条件见 §9.2 |\n')
            self.assertEqual(validate.repository_map_errors(root), [])

    def test_archived_row_must_state_retention_and_a_successor(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp,
                '| [`AGENTS.md`](../../AGENTS.md) | `reference` | `ARCHIVED` | 仅仓库 | old |\n')
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('ARCHIVED must state retention and a successor' in e
                            for e in errors), errors)

    def test_exception_section_must_name_private_and_derived_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'AGENTS.md').write_text('x\n', encoding='utf-8')
            target = root / validate.REPO_MAP_DOC
            target.parent.mkdir(parents=True)
            target.write_text(
                '# map\n\n## 3. 顶层目录与根文件\n\n' + MAP_HEADER
                + '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `ACTIVE` | 发行包 | x |\n',
                encoding='utf-8')
            errors = validate.repository_map_errors(root)
        self.assertTrue(any('例外登记' in e for e in errors), errors)
        self.assertTrue(any('derived-local' in e for e in errors), errors)

    def test_missing_map_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            errors = validate.repository_map_errors(Path(tmp))
        self.assertTrue(any('missing required document' in e or 'repository map' in e
                            for e in errors), errors)


class LegacyPathTests(unittest.TestCase):
    """A migrated path may only appear where the migration registry allows it."""

    OLD = 'old/thing.md'
    NEW = 'docs/thing.md'
    AUTH_OLD = 'kit/orchestration.md'
    AUTH_NEW = 'docs/orchestration.md'
    DEFERRED = '`DEFERRED`: #238 BRIDGE-1.7.1'

    def lifecycle(self, allowed='`docs/history.md`', replacement=None, note='moved',
                  old=None, new=None, extra_rows=''):
        old = self.OLD if old is None else old
        new = self.NEW if new is None else new
        if replacement is None:
            replacement = f'`{new}`'
        return ('# lifecycle\n\n'
                '### 7.1 旧路径登记（迁移 / 兼容例外）\n\n'
                '| 旧路径 | 替代路径 | 允许出现的文件 | 生效版本 | 说明 |\n'
                '|---|---|---|---|---|\n'
                f'| `{old}` | {replacement} | {allowed} | 1.5 | {note} |\n'
                + extra_rows)

    def tree(self, tmp, files, allowed='`docs/history.md`', replacement=None, note='moved',
             old=None, new=None, extra_rows=''):
        root = Path(tmp)
        for rel, text in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding='utf-8')
        target = root / validate.LIFECYCLE_DOC
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(self.lifecycle(allowed=allowed, replacement=replacement, note=note,
                                         old=old, new=new, extra_rows=extra_rows),
                          encoding='utf-8')
        return root

    def test_repository_registry_passes_and_is_only_required_upstream(self):
        if not (ROOT / validate.LIFECYCLE_DOC).is_file():
            # A package ships neither the lifecycle document nor a migrated
            # path, so the legacy gate must stay silent there.
            self.assertEqual(validate.legacy_path_errors(ROOT),
                             [f'missing legacy path registry: {validate.LIFECYCLE_DOC}'])
            return
        self.assertEqual(validate.legacy_path_errors(ROOT), [])

    def test_registered_file_may_name_the_legacy_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {
                self.NEW: '# thing\n',
                'docs/history.md': f'# history\n\nbefore: `{self.OLD}`\n',
            })
            self.assertEqual(validate.legacy_path_errors(root), [])

    def test_unregistered_file_naming_the_legacy_path_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {
                self.NEW: '# thing\n',
                'docs/history.md': f'# history\n\nbefore: `{self.OLD}`\n',
                'docs/notes.md': f'# notes\n\nread `{self.OLD}` first.\n',
            })
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('docs/notes.md: legacy path old/thing.md is not registered' in e
                            for e in errors), errors)

    def test_mention_inside_a_fenced_block_is_not_a_current_instruction(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {
                self.NEW: '# thing\n',
                'docs/history.md': '# history\n',
                'docs/example.md': f'# example\n\n```json\n{{"path": "{self.OLD}"}}\n```\n',
            })
            self.assertEqual(validate.legacy_path_errors(root), [])

    def test_registry_without_an_existing_replacement_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {'docs/history.md': '# history\n'},
                             replacement='`docs/missing-successor.md`')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('successor docs/missing-successor.md does not exist' in e
                            for e in errors), errors)

    def test_registry_naming_a_missing_allowed_file_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.NEW: '# thing\n'},
                             allowed='`docs/never-written.md`')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('allowed file docs/never-written.md does not exist' in e
                            for e in errors), errors)

    def test_legacy_path_still_present_on_disk_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.NEW: '# thing\n', self.OLD: '# duplicate authority\n',
                                   'docs/history.md': '# history\n'})
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('legacy path old/thing.md still exists' in e for e in errors), errors)

    def test_deferral_authorisation_table_is_exactly_one_pair(self):
        """No other path pair or task number may be silently authorised."""
        self.assertEqual(
            dict(validate.DEFERRAL_AUTHORISATIONS),
            {('kit/orchestration.md', 'docs/orchestration.md'):
                {'task': '238', 'marker': '`DEFERRED`: #238 BRIDGE-1.7.1'}})
        self.assertEqual(
            validate._deferral_state(self.DEFERRED, 'kit/orchestration.md',
                                     'docs/orchestration.md'), ('valid', ''))

    def test_deferred_row_is_limited_to_the_deferred_migration_state(self):
        """A valid deferral suspends exactly the migrated-state checks.

        The old path may still exist, may still be a release path, and may be
        referenced outside the allowed-file list until the migration executes.
        Deferral is bound to this exact path pair and to #238.
        """
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {
                self.AUTH_NEW: '# thing\n',
                self.AUTH_OLD: '# still the current authority\n',
                'docs/history.md': '# history\n',
                'docs/elsewhere.md': f'# elsewhere\n\nread `{self.AUTH_OLD}` first.\n',
            }, note=self.DEFERRED, old=self.AUTH_OLD, new=self.AUTH_NEW)
            with mock.patch.object(validate, 'REQUIRED',
                                   list(validate.REQUIRED) + [self.AUTH_OLD]):
                errors = validate.legacy_path_errors(root)
        self.assertEqual(errors, [])

    def test_deferred_row_still_requires_an_existing_successor(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {'docs/history.md': '# history\n'},
                             note=self.DEFERRED,
                             old=self.AUTH_OLD, new=self.AUTH_NEW)
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('successor docs/orchestration.md does not exist' in e
                            for e in errors), errors)

    def test_deferred_row_still_requires_its_declared_allowed_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.AUTH_OLD: '# current authority\n'},
                             allowed='`docs/never-written.md`', note=self.DEFERRED,
                             old=self.AUTH_OLD, new=self.AUTH_NEW)
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('allowed file docs/never-written.md does not exist' in e
                            for e in errors), errors)

    def test_deferred_row_whose_old_path_is_gone_is_reported_as_stale(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.AUTH_NEW: '# thing\n', 'docs/history.md': '# history\n'},
                             note=self.DEFERRED, old=self.AUTH_OLD, new=self.AUTH_NEW)
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('marked deferred but no longer exists' in e for e in errors), errors)

    def _deferral_error(self, note, *, allowed='`docs/history.md`'):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.AUTH_NEW: '# thing\n',
                                   self.AUTH_OLD: '# current authority\n',
                                   'docs/history.md': '# history\n'},
                             allowed=allowed, note=note,
                             old=self.AUTH_OLD, new=self.AUTH_NEW)
            return validate.legacy_path_errors(root)

    def test_deferred_row_requires_the_exact_authorised_marker(self):
        errors = self._deferral_error('`DEFERRED`: keep it for now')
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)
        self.assertTrue(any('must be exactly' in e for e in errors), errors)

    def test_deferral_is_rejected_for_another_path_pair(self):
        """The exception cannot be borrowed by a different migration row."""
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.NEW: '# thing\n', self.OLD: '# second authority\n',
                                   'docs/history.md': '# history\n'},
                             note=self.DEFERRED)
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)
        self.assertTrue(any('only authorised for' in e for e in errors), errors)

    def test_deferral_rejects_a_different_task_number(self):
        errors = self._deferral_error('`DEFERRED`: #999 BRIDGE-1.7.1')
        self.assertTrue(any('must be exactly' in e for e in errors), errors)

    def test_deferral_rejects_a_second_task_number(self):
        errors = self._deferral_error('`DEFERRED`: #238 and #999 BRIDGE-1.7.1')
        self.assertTrue(any('must be exactly' in e for e in errors), errors)

    def test_deferral_rejects_an_empty_reason(self):
        errors = self._deferral_error('`DEFERRED`:    ')
        self.assertTrue(any('must be exactly' in e for e in errors), errors)

    def test_deferral_rejects_a_contradictory_negation(self):
        errors = self._deferral_error('`DEFERRED`: #238 not deferred; the migration is complete')
        self.assertTrue(any('must be exactly' in e for e in errors), errors)

    def test_deferral_rejects_a_completion_claim_in_chinese(self):
        """Regression from review: a polite "no need to defer, done" is not a marker."""
        errors = self._deferral_error('`DEFERRED`: #238 无需延期，已完成')
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)

    def test_deferral_rejects_not_currently_deferred_wording(self):
        errors = self._deferral_error('`DEFERRED`: #238 not currently deferred')
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)

    def test_deferral_rejects_a_bare_task_number(self):
        errors = self._deferral_error('`DEFERRED`: #238')
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)

    def test_deferral_rejects_extra_text_after_the_canonical_marker(self):
        errors = self._deferral_error(self.DEFERRED + ' (temporary)')
        self.assertTrue(any('must be exactly' in e for e in errors), errors)

    def test_negated_deferral_marker_is_not_a_deferral(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.NEW: '# thing\n', self.OLD: '# second authority\n',
                                   'docs/history.md': '# history\n'},
                             note='NOT DEFERRED: the migration is complete')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)

    def test_lowercase_deferral_word_does_not_disable_the_strict_checks(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.NEW: '# thing\n', self.OLD: '# second authority\n',
                                   'docs/history.md': '# history\n'},
                             note='deferred to the next release')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)

    def test_deferral_marker_outside_the_note_column_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, {self.NEW: '# thing\n', self.OLD: '# second authority\n',
                                   'docs/history.md': '# history\n'},
                             allowed='`docs/history.md` `DEFERRED`', note='moved')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed deferral marker' in e for e in errors), errors)
        self.assertTrue(any('说明 column' in e for e in errors), errors)

    def test_a_malformed_row_next_to_a_valid_row_fails_closed(self):
        """A valid row must not mask a row whose old/new paths cannot be parsed."""
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {self.NEW: '# thing\n', 'docs/history.md': '# history\n'},
                extra_rows='| `old/broken.md` | no-backticked-new | `docs/history.md` | '
                           '1.5 | moved |\n')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed 旧路径登记 row' in e for e in errors), errors)

    def test_malformed_row_with_deferred_outside_the_note_column_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {self.NEW: '# thing\n', 'docs/history.md': '# history\n'},
                extra_rows='| `old/broken.md` | no-backticked-new | `DEFERRED` | 1.5 | '
                           'moved |\n')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed 旧路径登记 row' in e for e in errors), errors)
        self.assertTrue(any('outside the 说明 column' in e for e in errors), errors)

    def test_malformed_row_naming_an_existing_old_file_is_reported_without_probing(self):
        """A malformed row is reported; its paths are never used as filesystem input.

        The previous version of this test expected a "still exists" detail. That
        detail required stat-ing an untrusted path from the malformed row, which
        is a privacy/exfiltration risk, so the assertion is changed (by the
        owner's explicit authorisation) to prove fail-closed reporting *and*
        that the named path is not probed.
        """
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {self.AUTH_OLD: '# authority\n', self.AUTH_NEW: '# successor\n',
                      'docs/history.md': '# history\n', 'old/legacy.md': '# still here\n'},
                note=self.DEFERRED, old=self.AUTH_OLD, new=self.AUTH_NEW,
                extra_rows='| `old/legacy.md` | no-backticked-new | `docs/history.md` | '
                           '1.5 | moved |\n')
            calls = []
            with recording_fs() as calls:
                errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed 旧路径登记 row' in e for e in errors), errors)
        self.assertFalse(any('old/legacy.md' in arg for _, arg in calls), calls)
        self.assertTrue(calls, 'the deferred row should still be checked')

    def test_malformed_rows_never_probe_relative_absolute_or_symlink_escapes(self):
        with tempfile.TemporaryDirectory() as tmp, \
                tempfile.TemporaryDirectory() as outside_tmp:
            outside = Path(outside_tmp) / 'outside.md'
            outside.write_text('# outside\n', encoding='utf-8')
            root = self.tree(
                tmp, {self.AUTH_OLD: '# authority\n', self.AUTH_NEW: '# successor\n',
                      'docs/history.md': '# history\n'},
                note=self.DEFERRED, old=self.AUTH_OLD, new=self.AUTH_NEW,
                extra_rows=(
                    '| `../outside.md` | no-backticked-new | `docs/history.md` | 1.5 | '
                    'moved |\n'
                    '| `/etc/hostname` | no-backticked-new | `docs/history.md` | 1.5 | '
                    'moved |\n'
                    '| `escape-link` | no-backticked-new | `docs/history.md` | 1.5 | '
                    'moved |\n'))
            os.symlink(outside, root / 'escape-link')
            with recording_fs() as calls:
                errors = validate.legacy_path_errors(root)
        malformed = [e for e in errors if 'malformed 旧路径登记 row' in e]
        self.assertEqual(len(malformed), 3, errors)
        for needle in ('../outside.md', '/etc/hostname', 'escape-link'):
            self.assertFalse(any(needle in arg for _, arg in calls), (needle, calls))
        self.assertTrue(calls, 'the deferred row should still be checked')

    def test_malformed_row_with_multiple_old_paths_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {self.NEW: '# thing\n', 'docs/history.md': '# history\n'},
                extra_rows='| `old/a.md` `old/b.md` | `docs/new.md` | `docs/history.md` | '
                           '1.5 | moved |\n')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed 旧路径登记 row' in e for e in errors), errors)
        self.assertTrue(any('exactly one backticked path' in e for e in errors), errors)

    def test_malformed_row_with_multiple_new_paths_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {self.NEW: '# thing\n', 'docs/history.md': '# history\n'},
                extra_rows='| `old/a.md` | `docs/new.md` `docs/new2.md` | `docs/history.md` '
                           '| 1.5 | moved |\n')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed 旧路径登记 row' in e for e in errors), errors)
        self.assertTrue(any('exactly one backticked path' in e for e in errors), errors)

    def test_rows_with_three_or_four_columns_fail_closed(self):
        for row in (
            '| `old/a.md` | `docs/new.md` | `docs/history.md` |\n',
            '| `old/a.md` | `docs/new.md` | `docs/history.md` | 1.5 |\n',
        ):
            with self.subTest(row=row), tempfile.TemporaryDirectory() as tmp:
                root = self.tree(
                    tmp, {self.NEW: '# thing\n', 'docs/history.md': '# history\n'},
                    extra_rows=row)
                errors = validate.legacy_path_errors(root)
            self.assertTrue(any('malformed 旧路径登记 row' in e for e in errors), errors)
            self.assertTrue(any('exactly 5 columns' in e for e in errors), errors)

    def test_row_with_too_few_columns_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {self.NEW: '# thing\n', 'docs/history.md': '# history\n'},
                extra_rows='| `old/thing.md` | `docs/thing.md` |\n')
            errors = validate.legacy_path_errors(root)
        self.assertTrue(any('malformed 旧路径登记 row' in e for e in errors), errors)

    def test_a_second_valid_row_is_accepted(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {self.NEW: '# thing\n', 'docs/second.md': '# second\n',
                      'docs/history.md': '# history\n'},
                extra_rows='| `old/second.md` | `docs/second.md` | `docs/history.md` | '
                           '1.5 | moved |\n')
            self.assertEqual(validate.legacy_path_errors(root), [])

    def test_other_rows_stay_strict_while_one_row_is_deferred(self):
        other_old, other_new = 'old/other.md', 'docs/other.md'
        text = ('# lifecycle\n\n'
                '### 7.1 旧路径登记（迁移 / 兼容例外）\n\n'
                '| 旧路径 | 替代路径 | 允许出现的文件 | 生效版本 | 说明 |\n'
                '|---|---|---|---|---|\n'
                f'| `{self.AUTH_OLD}` | `{self.AUTH_NEW}` | `docs/history.md` | 1.5 | '
                f'{self.DEFERRED} |\n'
                f'| `{other_old}` | `{other_new}` | `docs/history.md` | 1.5 | moved |\n')
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel, content in {self.AUTH_NEW: '# thing\n', self.AUTH_OLD: '# authority\n',
                                 other_new: '# other\n', other_old: '# duplicate\n',
                                 'docs/history.md': '# history\n'}.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding='utf-8')
            target = root / validate.LIFECYCLE_DOC
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text, encoding='utf-8')
            errors = validate.legacy_path_errors(root)
        self.assertFalse(any('kit/orchestration.md still exists' in e for e in errors), errors)
        self.assertTrue(any('legacy path old/other.md still exists' in e for e in errors), errors)


class LegacyPathSafetyTests(unittest.TestCase):
    """Paths from the registry must never become filesystem input outside root."""

    AUTH_OLD = 'kit/orchestration.md'
    AUTH_NEW = 'docs/orchestration.md'
    DEFERRED = '`DEFERRED`: #238 BRIDGE-1.7.1'
    HEADER = ('# lifecycle\n\n'
              '### 7.1 旧路径登记（迁移 / 兼容例外）\n\n'
              '| 旧路径 | 替代路径 | 允许出现的文件 | 生效版本 | 说明 |\n'
              '|---|---|---|---|---|\n')

    def table(self, *rows):
        return self.HEADER + ''.join(rows)

    def tree(self, tmp, files, *rows):
        root = Path(tmp)
        for rel, text in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding='utf-8')
        target = root / validate.LIFECYCLE_DOC
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(self.table(*rows), encoding='utf-8')
        return root

    def control_row(self):
        return (f'| `{self.AUTH_OLD}` | `{self.AUTH_NEW}` | `docs/history.md` | 1.5 | '
                f'{self.DEFERRED} |\n')

    def base_files(self):
        return {self.AUTH_OLD: '# authority\n', self.AUTH_NEW: '# successor\n',
                'docs/history.md': '# history\n'}

    def assert_not_probed(self, calls, needles):
        rendered = [arg for _, arg in calls]
        for needle in needles:
            self.assertFalse(any(needle in item for item in rendered), (needle, rendered))

    def test_absolute_paths_in_old_new_and_allowed_are_not_probed(self):
        rows = (
            self.control_row(),
            '| `  /etc/hostname  ` | `docs/history.md` | `docs/history.md` | 1.5 | moved |\n',
            '| `old/a.md` | `  /etc/hostname  ` | `docs/history.md` | 1.5 | moved |\n',
            '| `old/b.md` | `docs/history.md` | `  /etc/hostname  ` | 1.5 | moved |\n',
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, self.base_files(), *rows)
            with recording_fs() as calls:
                errors = validate.legacy_path_errors(root)
        self.assertEqual(sum('absolute' in error for error in errors), 3, errors)
        self.assert_not_probed(calls, ['/etc/hostname'])

    def test_parent_traversal_in_old_new_and_allowed_is_not_probed(self):
        rows = (
            self.control_row(),
            '| `../outside.md` | `docs/history.md` | `docs/history.md` | 1.5 | moved |\n',
            '| `old/a.md` | `../outside.md` | `docs/history.md` | 1.5 | moved |\n',
            '| `old/b.md` | `docs/history.md` | `../outside.md` | 1.5 | moved |\n',
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, self.base_files(), *rows)
            with recording_fs() as calls:
                errors = validate.legacy_path_errors(root)
        self.assertEqual(sum('parent traversal' in error for error in errors), 3, errors)
        self.assert_not_probed(calls, ['..'])

    def test_symlinks_to_outside_are_refused_without_following(self):
        with tempfile.TemporaryDirectory() as tmp, \
                tempfile.TemporaryDirectory() as outside_tmp:
            outside_dir = Path(outside_tmp)
            outside_file = outside_dir / 'outside.md'
            outside_file.write_text('# outside\n', encoding='utf-8')
            root = self.tree(
                tmp, self.base_files(),
                self.control_row(),
                '| `old-link` | `docs/history.md` | `docs/history.md` | 1.5 | moved |\n',
                '| `old/a.md` | `new-link` | `docs/history.md` | 1.5 | moved |\n',
                '| `old/b.md` | `docs/history.md` | `allowed-link` | 1.5 | moved |\n',
                '| `old/c.md` | `linkdir/outside.md` | `docs/history.md` | 1.5 | moved |\n')
            os.symlink(outside_file, root / 'old-link')
            os.symlink(outside_file, root / 'new-link')
            os.symlink(outside_file, root / 'allowed-link')
            os.symlink(outside_dir, root / 'linkdir')
            with recording_fs() as calls:
                errors = validate.legacy_path_errors(root)
        self.assertEqual(sum('symlink' in error for error in errors), 4, errors)
        self.assert_not_probed(calls, [str(outside_file), str(outside_dir), 'outside.md'])
        for error in errors:
            self.assertNotIn(str(outside_file), error)
            self.assertNotIn(str(outside_dir), error)

    def test_unsafe_paths_fail_closed_on_a_platform_without_dir_fd(self):
        with tempfile.TemporaryDirectory() as tmp, \
                tempfile.TemporaryDirectory() as outside_tmp:
            outside_dir = Path(outside_tmp)
            outside_file = outside_dir / 'outside.md'
            outside_file.write_text('# outside\n', encoding='utf-8')
            root = self.tree(
                tmp, self.base_files(),
                self.control_row(),
                '| `  /etc/hostname  ` | `docs/history.md` | `docs/history.md` | 1.5 | moved |\n',
                '| `old/a.md` | `../outside.md` | `docs/history.md` | 1.5 | moved |\n',
                '| `old/b.md` | `docs/history.md` | `allowed-link` | 1.5 | moved |\n',
                '| `old/c.md` | `linkdir/outside.md` | `docs/history.md` | 1.5 | moved |\n')
            os.symlink(outside_file, root / 'allowed-link')
            os.symlink(outside_dir, root / 'linkdir')
            with mock.patch.object(validate, '_DIR_FD_SAFE', False):
                with recording_fs() as calls:
                    errors = validate.legacy_path_errors(root)
        self.assertEqual(len([e for e in errors if 'unsafe' in e]), 4, errors)
        self.assert_not_probed(calls, ['/etc/hostname', '..', str(outside_file),
                                       str(outside_dir), 'outside.md'])

    def test_valid_rows_still_pass_without_dir_fd(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(
                tmp, {'docs/second.md': '# second\n', 'docs/history.md': '# history\n'},
                '| `old/second.md` | `docs/second.md` | `docs/history.md` | 1.5 | moved |\n')
            with mock.patch.object(validate, '_DIR_FD_SAFE', False):
                errors = validate.legacy_path_errors(root)
        self.assertEqual(errors, [])

    def test_exact_deferral_still_passes_without_dir_fd(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.tree(tmp, self.base_files(), self.control_row())
            with mock.patch.object(validate, '_DIR_FD_SAFE', False):
                errors = validate.legacy_path_errors(root)
        self.assertEqual(errors, [])


class DocumentationImpactTests(unittest.TestCase):
    """Every important change records UPDATE / NO_CHANGE / NOT_APPLICABLE plus a reason."""

    HEADER = ('  | path | status | change or reason |\n'
              '  |---|---|---|\n')

    def impact(self, rows):
        return ('- **Task ID:** T-1\n'
                '- **Title:** t\n'
                '- **Documentation impact:**\n'
                + self.HEADER + rows)

    def errors(self, rows, header=None):
        text = self.impact(rows)
        if header is not None:
            text = text.replace(self.HEADER, header)
        return validate.docs_impact_errors(text, label='packet')

    def test_update_and_no_change_rows_pass(self):
        rows = ('  | `docs/README.md` | UPDATE | added the gate section |\n'
                '  | `AGENTS.md` | NO_CHANGE | no rule or wording changed |\n')
        self.assertEqual(self.errors(rows), [])

    def test_not_applicable_with_a_reason_passes(self):
        rows = '  | `docs/orchestration.md` | NOT_APPLICABLE | no contract field changed |\n'
        self.assertEqual(self.errors(rows), [])

    def test_missing_field_is_reported(self):
        errors = validate.docs_impact_errors('- **Task ID:** T-1\n', label='packet')
        self.assertTrue(any('missing required field: documentation impact' in e
                            for e in errors), errors)

    def test_missing_table_is_reported(self):
        errors = validate.docs_impact_errors(
            '- **Task ID:** T-1\n- **Documentation impact:** none\n', label='packet')
        self.assertTrue(any('documentation impact table not found' in e for e in errors), errors)

    def test_unknown_status_is_reported(self):
        errors = self.errors('  | `docs/README.md` | DONE | x |\n')
        self.assertTrue(any('unknown status: DONE' in e for e in errors), errors)

    def test_no_change_without_a_reason_is_reported(self):
        for reason in ('(none)', 'none', 'N/A', ''):
            with self.subTest(reason=reason):
                errors = self.errors(f'  | `AGENTS.md` | NO_CHANGE | {reason} |\n')
                self.assertTrue(any('NO_CHANGE without a reason' in e for e in errors), errors)

    def test_not_applicable_without_a_reason_is_reported(self):
        errors = self.errors('  | `AGENTS.md` | NOT_APPLICABLE | |\n')
        self.assertTrue(any('NOT_APPLICABLE without a reason' in e for e in errors), errors)

    def test_update_without_a_change_description_is_reported(self):
        errors = self.errors('  | `docs/README.md` | UPDATE | |\n')
        self.assertTrue(any('UPDATE without a change description' in e for e in errors), errors)

    def test_empty_table_is_reported(self):
        errors = self.errors('')
        self.assertTrue(any('lists no documents' in e for e in errors), errors)

    def test_duplicate_path_is_reported(self):
        rows = ('  | `docs/README.md` | UPDATE | a |\n'
                '  | `docs/README.md` | NO_CHANGE | b |\n')
        errors = self.errors(rows)
        self.assertTrue(any('lists docs/README.md more than once' in e for e in errors), errors)

    def test_escaping_path_is_reported(self):
        errors = self.errors('  | `../outside.md` | UPDATE | a |\n')
        self.assertTrue(any('must be repo-relative' in e for e in errors), errors)

    def test_template_and_checklist_carry_the_impact_contract(self):
        self.assertEqual(validate.docs_impact_template_errors(ROOT), [])

    def test_packet_without_an_impact_record_is_rejected_when_required(self):
        builder = TaskPacketMatrixTests('test_legal_packet_passes')
        builder.evidence_fields, builder.status_values = canonical()
        builder.structured = validate.canonical_packet_fields(
            (ROOT / validate.CORE_DOC).read_text(encoding='utf-8'))
        text = builder.packet(impact=False)
        errors = validate.validate_task_packet(
            text, builder.evidence_fields, builder.status_values,
            label='packet', structured_fields=builder.structured,
            require_docs_impact=True)
        self.assertTrue(any('missing required field: documentation impact' in e
                            for e in errors), errors)

    def test_packet_with_an_impact_record_passes_when_required(self):
        builder = TaskPacketMatrixTests('test_legal_packet_passes')
        builder.evidence_fields, builder.status_values = canonical()
        builder.structured = validate.canonical_packet_fields(
            (ROOT / validate.CORE_DOC).read_text(encoding='utf-8'))
        text = builder.packet()
        errors = validate.validate_task_packet(
            text, builder.evidence_fields, builder.status_values,
            label='packet', structured_fields=builder.structured,
            require_docs_impact=True)
        self.assertEqual(errors, [])


class PlanStatusTests(unittest.TestCase):
    """The plan may only assert what the repository can prove; the rest is manual."""

    TABLE = ('## 1. 当前状态（唯一状态表）\n\n'
             '| 任务 | 交付 | 状态 | 依赖 / 阻塞 / 下一步 |\n|---|---|---|---|\n')

    def plan(self, tmp, rows):
        root = Path(tmp)
        target = root / validate.PLAN_DOC
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text('# plan\n\n' + self.TABLE + rows, encoding='utf-8')
        return root

    def test_plan_passes_and_reports_manual_verification(self):
        if not (ROOT / validate.PLAN_DOC).is_file():
            self.assertEqual(validate.plan_status_errors(ROOT),
                             [f'missing phase plan: {validate.PLAN_DOC}'])
            self.assertEqual(validate.plan_status_manual_lines(ROOT), [])
            return
        self.assertEqual(validate.plan_status_errors(ROOT), [])
        lines = validate.plan_status_manual_lines(ROOT)
        self.assertTrue(lines)
        self.assertIn('待人工核验', '\n'.join(lines))
        self.assertIn('#154', '\n'.join(lines))

    def test_unknown_status_token_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.plan(tmp, '| [#1](https://github.com/o/r/issues/1) | x | `SHIPPED` | y |\n')
            errors = validate.plan_status_errors(root)
        self.assertTrue(any('status SHIPPED is not a known task state' in e for e in errors), errors)

    def test_completion_claim_without_evidence_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.plan(tmp, '| [#1](https://github.com/o/r/issues/1) | x | `VERIFIED` | y |\n')
            errors = validate.plan_status_errors(root)
        self.assertTrue(any('claims VERIFIED without an evidence pointer' in e
                            for e in errors), errors)

    def test_completion_claim_with_a_link_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.plan(tmp, '| [#1](https://github.com/o/r/issues/1) | x | `VERIFIED` '
                                  '| [PR](https://github.com/o/r/pull/2) merged |\n')
            self.assertEqual(validate.plan_status_errors(root), [])

    def test_negated_completion_is_not_a_claim(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.plan(tmp, '| [#1](https://github.com/o/r/issues/1) | x | `OPEN`；未 `VERIFIED` | y |\n')
            self.assertEqual(validate.plan_status_errors(root), [])

    def test_missing_status_table_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / validate.PLAN_DOC
            target.parent.mkdir(parents=True)
            target.write_text('# plan\n\nno table here\n', encoding='utf-8')
            errors = validate.plan_status_errors(root)
        self.assertTrue(any('no task status table found' in e for e in errors), errors)

    def test_reading_the_plan_never_writes_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.plan(tmp, '| [#1](https://github.com/o/r/issues/1) | x | `OPEN` | y |\n')
            before = (root / validate.PLAN_DOC).read_bytes()
            validate.plan_status_errors(root)
            validate.plan_status_manual_lines(root)
            self.assertEqual((root / validate.PLAN_DOC).read_bytes(), before)


class ReleaseConsistencyTests(unittest.TestCase):
    """REQUIRED, MANIFEST and the package self-check must agree on one rule set."""

    def rules(self, **overrides):
        arguments = dict(
            required=list(validate.REQUIRED),
            package_doc_paths=set(),
            forbidden_paths={'scripts/build_release.py'},
            forbidden_segments={'.orchestration', 'release', '.worktrees', '.workbuddy',
                                '.git', '.local'},
        )
        arguments.update(overrides)
        return validate.release_rule_errors(**arguments)

    def test_repository_rules_agree(self):
        self.assertEqual(self.rules(), [])
        self.assertEqual(validate.release_consistency_errors(ROOT), [])

    def test_upstream_design_document_in_required_is_reported(self):
        errors = self.rules(required=list(validate.REQUIRED) + ['docs/design/resource-locks.md'])
        self.assertTrue(any('must not ship' in e and 'docs/design/resource-locks.md' in e
                            for e in errors), errors)

    def test_archived_document_in_required_is_reported(self):
        errors = self.rules(required=list(validate.REQUIRED) + ['docs/architecture/document-lifecycle.md'])
        self.assertTrue(any('must not ship' in e for e in errors), errors)

    def test_build_script_must_be_forbidden(self):
        errors = self.rules(forbidden_paths=set())
        self.assertTrue(any('must be listed as a forbidden release path' in e for e in errors), errors)

    def test_private_segment_in_required_is_reported(self):
        errors = self.rules(required=list(validate.REQUIRED) + ['.orchestration/state.sqlite3'])
        self.assertTrue(any('forbidden path segment' in e for e in errors), errors)

    def test_allowlist_entry_outside_required_is_reported(self):
        errors = self.rules(package_doc_paths={'docs/orchestration.md', 'docs/README.md'})
        self.assertTrue(any('names a file that is not in REQUIRED' in e for e in errors), errors)

    def test_allowlist_may_only_name_docs_files(self):
        errors = self.rules(package_doc_paths={'AGENTS.md'})
        self.assertTrue(any('may only name docs/ files' in e for e in errors), errors)

    def test_missing_private_segment_rule_is_reported(self):
        errors = self.rules(forbidden_segments={'release'})
        self.assertTrue(any('must forbid the path segment .orchestration' in e for e in errors), errors)

    def test_release_standard_must_document_the_allowlist(self):
        if not BUILD_SCRIPT.is_file():
            # The builder never ships, so a package has nothing to compare.
            self.assertEqual(validate.release_consistency_errors(ROOT), [])
            return
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'scripts').mkdir()
            for name in ('build_release.py', 'check_drift.py'):
                (root / 'scripts' / name).write_text(
                    (ROOT / 'scripts' / name).read_text(encoding='utf-8'), encoding='utf-8')
            (root / 'release').mkdir()
            (root / 'release' / 'README.md').write_text('# release\n\nno allowlist here\n',
                                                        encoding='utf-8')
            errors = validate.release_consistency_errors(root)
        self.assertTrue(any('release/README.md must document' in e for e in errors), errors)


class IsolatedLayoutEntryTests(unittest.TestCase):
    """An isolated install has no kit-root AGENTS.md; that is never a missing file."""

    def test_kit_root_entry_is_not_required_in_the_isolated_layout(self):
        kit_required = (validate.ISOLATED_REQUIRED if hasattr(validate, 'ISOLATED_REQUIRED')
                        else validate.REQUIRED)
        self.assertNotIn('AGENTS.md', validate.ISOLATED_REQUIRED)
        self.assertIn('.gitignore', validate.ISOLATED_MANIFEST_PATHS)
        self.assertTrue(kit_required)

    def test_isolated_tree_does_not_report_a_missing_kit_root_agents_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            host = Path(tmp)
            root = host / 'agentorch'
            root.mkdir()
            (root / 'VERSION.md').write_text(
                (ROOT / 'VERSION.md').read_text(encoding='utf-8'), encoding='utf-8')
            (root / 'MANIFEST.json').write_text('{}', encoding='utf-8')
            (host / 'AGENTS.md').write_text('# host rules\n', encoding='utf-8')
            errors, _ = validate.validate_kit(root)
        self.assertFalse(any('missing required file: AGENTS.md' in e for e in errors), errors)

    def test_a_plain_checkout_still_requires_the_root_agents_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            errors, _ = validate.validate_kit(Path(tmp))
        self.assertTrue(any('missing required file: AGENTS.md' in e for e in errors), errors)

    def test_isolated_manifest_paths_are_the_shipped_set_plus_the_host_ignore(self):
        self.assertEqual(set(validate.ISOLATED_MANIFEST_PATHS),
                         set(validate.ISOLATED_REQUIRED) | {'.gitignore'})


class DocumentGateBoundaryTests(unittest.TestCase):
    """The gates must stay upstream-only and must not police a host project."""

    def downstream_tree(self, tmp):
        root = Path(tmp)
        for rel in validate.REQUIRED:
            target = root / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / rel, target)
        (root / 'docs').mkdir(parents=True, exist_ok=True)
        (root / 'docs' / 'PROJECT.md').write_text('# project\n\n- `edition`：`github`\n',
                                                  encoding='utf-8')
        (root / 'docs' / 'PLAN.md').write_text('# plan\n\n## 设计目标\n\nx\n', encoding='utf-8')
        return root

    def test_host_project_files_do_not_need_a_map_row(self):
        # A host project keeps its own source tree. Only the governance surface
        # (root entry files, docs/, editions/, templates/) is registered; source,
        # test and vendored files never force an edit to the upstream map.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'AGENTS.md').write_text('x\n', encoding='utf-8')
            (root / 'docs').mkdir()
            (root / 'docs' / 'orchestration.md').write_text('x\n', encoding='utf-8')
            target = root / validate.REPO_MAP_DOC
            target.parent.mkdir(parents=True)
            target.write_text(
                registration_map(
                    '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `ACTIVE` | 发行包 | x |\n'
                    '| [`docs/orchestration.md`](../orchestration.md) | `authoritative` '
                    '| `ACTIVE` | 发行包 | x |\n'),
                encoding='utf-8')
            (root / 'src').mkdir()
            (root / 'src' / 'app.py').write_text('x = 1\n', encoding='utf-8')
            (root / 'scripts').mkdir()
            (root / 'scripts' / 'extra_tool.py').write_text('# tool\n', encoding='utf-8')
            (root / 'tests').mkdir()
            (root / 'tests' / 'test_project.py').write_text('# test\n', encoding='utf-8')
            vendored = root / 'node_modules' / 'plugin'
            vendored.mkdir(parents=True)
            (vendored / 'README.md').write_text('[broken](missing.md)\n', encoding='utf-8')
            errors = validate.repository_map_errors(root)
        self.assertEqual(errors, [])

    def test_a_downstream_tree_does_not_require_a_map_and_keeps_the_host_ignore(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.downstream_tree(tmp)
            ignore = root / '.gitignore'
            host_ignore = '# host rules only\n/build/\n'
            ignore.write_text(host_ignore, encoding='utf-8')
            errors, _ = validate.validate_kit(root)
            self.assertFalse(any('.gitignore' in error for error in errors), errors)
            self.assertFalse(any('repository map' in error for error in errors), errors)
            self.assertEqual(ignore.read_text(encoding='utf-8'), host_ignore)

    def test_a_broken_link_in_the_repository_map_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / validate.REPO_MAP_DOC
            target.parent.mkdir(parents=True)
            target.write_text(
                registration_map(
                    '| [`AGENTS.md`](../../AGENTS.md) | `authoritative` | `ACTIVE` | 发行包 | x |\n')
                + '\nSee [the missing design](missing-design.md).\n', encoding='utf-8')
            (root / 'AGENTS.md').write_text('x\n', encoding='utf-8')
            errors, _ = validate.validate_kit(root)
        expected = f'{validate.REPO_MAP_DOC}: broken relative link: missing-design.md'
        self.assertTrue(any(expected in e for e in errors), errors)

    def test_cli_prints_the_manual_verification_line_without_failing(self):
        result = subprocess.run([sys.executable, '-B', str(SCRIPT)],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('Kit validation passed', result.stdout)
        if UPSTREAM_CHECKOUT:
            self.assertIn(validate.PLAN_UNPROVEN_NOTE, result.stdout)
            self.assertIn('#154', result.stdout)
        else:
            # No phase plan ships, so there is nothing to verify manually.
            self.assertNotIn(validate.PLAN_UNPROVEN_NOTE, result.stdout)


class BridgeRegistryReadBoundaryTests(unittest.TestCase):
    """The 1.7.1 bridge must not run reads the published v1.7.0 lacks.

    `legacy_path_errors`, `_safe_registry_stat` and
    `repository_map_coverage_errors` read the whole tree or stat registered
    paths, and the published v1.7.0 validator has none of them. This release
    does not claim those reads are complete, race-free or a security proof.
    `validate_kit` / `documentation_consistency_errors` therefore never call
    them: no copyable file (`docs/upgrade.md` included) or symlink in the tree
    can switch them on. The functions remain for the repository's own tests to
    call directly. A release package and a host project must never reach them,
    not even when the host tree carries ordinary files such as `docs/notes.md`
    or `src/app.py`.
    """

    REGISTRY_FUNCTIONS = ('repository_map_errors', 'legacy_path_errors',
                          '_safe_registry_stat', 'repository_map_coverage_errors')

    def shipped_tree(self, root):
        for rel in validate.REQUIRED:
            target = root / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / rel, target)
        return root

    def package_tree(self, root):
        return self.shipped_tree(root)

    def downstream_tree(self, root):
        self.shipped_tree(root)
        (root / 'docs').mkdir(parents=True, exist_ok=True)
        (root / 'docs' / 'PROJECT.md').write_text(
            '# project\n\n- `edition`：`github`\n', encoding='utf-8')
        (root / 'docs' / 'PLAN.md').write_text('# plan\n\n## 设计目标\n\nx\n',
                                               encoding='utf-8')
        # Ordinary project files. None of them is `docs/upgrade.md`, so none may
        # switch the repository-only registry gates on.
        (root / 'docs' / 'notes.md').write_text('# notes\n\nsee `kit/orchestration.md`\n',
                                                encoding='utf-8')
        (root / 'src').mkdir(exist_ok=True)
        (root / 'src' / 'app.py').write_text('x = 1\n', encoding='utf-8')
        (root / '.github' / 'workflows').mkdir(parents=True, exist_ok=True)
        (root / '.github' / 'workflows' / 'ci.yml').write_text('name: ci\n', encoding='utf-8')
        (root / 'README.md').write_text('# host project\n', encoding='utf-8')
        return root

    def registry_spies(self, calls):
        def counting(name):
            def spy(*args, **kwargs):
                calls[name] += 1
                return []
            return spy
        return [mock.patch.object(validate, name, counting(name))
                for name in self.REGISTRY_FUNCTIONS]

    def zero_calls(self):
        return {name: 0 for name in self.REGISTRY_FUNCTIONS}

    def run_both(self, root):
        """Run both entry points under registry spies and read recording."""
        reads = []
        real_read_text, real_read_bytes = Path.read_text, Path.read_bytes

        def read_text(path, *args, **kwargs):
            reads.append(os.path.realpath(path))
            return real_read_text(path, *args, **kwargs)

        def read_bytes(path, *args, **kwargs):
            reads.append(os.path.realpath(path))
            return real_read_bytes(path, *args, **kwargs)

        calls = self.zero_calls()
        patches = self.registry_spies(calls)
        try:
            for patch in patches:
                patch.start()
            with mock.patch.object(Path, 'read_text', read_text), \
                    mock.patch.object(Path, 'read_bytes', read_bytes):
                errors, _ = validate.validate_kit(root)
                consistency = validate.documentation_consistency_errors(root)
        finally:
            for patch in reversed(patches):
                patch.stop()
        return errors, consistency, calls, reads

    def assert_no_registry_reads(self, root):
        errors, consistency, calls, _ = self.run_both(root)
        self.assertEqual(errors, [])
        self.assertEqual(consistency, [])
        self.assertEqual(calls, self.zero_calls())

    def add_canary_symlink(self, root, canary):
        """Bait a tree scan: an in-tree link to an out-of-tree canary file."""
        try:
            (root / 'docs' / 'linked.md').symlink_to(canary)
        except OSError as exc:
            self.fail('cannot create the docs/linked.md symlink fixture: '
                      f'{exc} (this test must not be skipped)')

    def marker_tree(self, base, kind, canary):
        """A downstream tree that also carries `docs/upgrade.md`.

        `kind='file'` writes an ordinary file; `kind='symlink'` makes the marker
        a link to the out-of-tree canary, so any read of the marker through the
        link is observable. A failed symlink creation fails the test; it is not
        skipped.
        """
        root = self.downstream_tree(base / 'project')
        marker = root / validate.UPSTREAM_MARKER_DOC
        if kind == 'file':
            marker.write_text('# upgrade\n', encoding='utf-8')
        else:
            try:
                marker.symlink_to(canary)
            except OSError as exc:
                self.fail(f'cannot create the {validate.UPSTREAM_MARKER_DOC} '
                          f'symlink fixture: {exc} (this test must not be skipped)')
        self.add_canary_symlink(root, canary)
        return root

    def assert_canary_unread(self, reads, canary):
        self.assertNotIn(os.path.realpath(canary), reads)
        self.assertNotIn(str(canary), reads)

    def test_package_validation_skips_the_registry_reads(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.package_tree(Path(tmp))
            self.assertEqual(validate.tree_mode(root), validate.TREE_PACKAGE)
            self.assert_no_registry_reads(root)

    def test_downstream_validation_skips_the_registry_reads(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.downstream_tree(Path(tmp))
            self.assertEqual(validate.tree_mode(root), validate.TREE_DOWNSTREAM)
            self.assert_no_registry_reads(root)

    def test_validation_never_reads_an_out_of_tree_canary(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            canary = base / 'canary.md'
            canary.write_text('# canary\n\nOUT-OF-TREE-CANARY\n', encoding='utf-8')
            root = self.downstream_tree(base / 'project')
            # A link inside the tree points at the canary. A scan that followed
            # it would read a file outside the validated root.
            self.add_canary_symlink(root, canary)
            errors, consistency, calls, reads = self.run_both(root)
        self.assertEqual(errors, [])
        self.assertEqual(consistency, [])
        self.assertEqual(calls, self.zero_calls())
        self.assert_canary_unread(reads, canary)

    def test_marker_file_in_a_downstream_tree_skips_the_registry_reads(self):
        # A downstream tree (docs/PROJECT.md) that also carries an ordinary
        # docs/upgrade.md used to call repository_map_errors / legacy_path_errors
        # and could reach the whole-tree scan and _safe_registry_stat. Neither
        # entry point may call those functions for such a tree.
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            canary = base / 'canary.md'
            canary.write_text('# canary\n\nOUT-OF-TREE-CANARY\n', encoding='utf-8')
            root = self.marker_tree(base, 'file', canary)
            self.assertEqual(validate.tree_mode(root), validate.TREE_UPSTREAM)
            errors, consistency, calls, reads = self.run_both(root)
        self.assertEqual(calls, self.zero_calls())
        self.assert_canary_unread(reads, canary)
        # A plain marker still selects the upstream document set, which is the
        # documented "a downstream project must not create docs/upgrade.md"
        # behaviour: a plain, in-tree requirement read, not a registry read.
        self.assertTrue(errors, errors)

    def test_marker_symlink_in_a_downstream_tree_skips_the_registry_reads(self):
        # The marker is a symlink to an ordinary file outside the tree. It must
        # neither switch the tree mode nor let a document read follow the link.
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            canary = base / 'canary.md'
            canary.write_text('# canary\n\nOUT-OF-TREE-CANARY\n', encoding='utf-8')
            root = self.marker_tree(base, 'symlink', canary)
            self.assertEqual(validate.tree_mode(root), validate.TREE_DOWNSTREAM)
            errors, consistency, calls, reads = self.run_both(root)
        self.assertEqual(errors, [])
        self.assertEqual(consistency, [])
        self.assertEqual(calls, self.zero_calls())
        self.assert_canary_unread(reads, canary)


class BatchCapabilityAssetTests(unittest.TestCase):
    """The batch coordinator ships; its two test modules stay repository-only.

    The release package runs `unittest discover` over the *shipped* tests, so an
    unconditional presence assertion for a test file that is deliberately not
    packaged would break the release self-check inside the very package it
    checks. Presence of the two repository-only modules is therefore asserted
    only in an upstream checkout (where they exist by definition). Downstream
    trees are not asserted to lack them: a downstream project may vendor or add
    those files, and the cleaned extracted-package self-check in
    `scripts/build_release.py` already proves the archive omits them. Shipping a
    batch *module* is different: those files are in REQUIRED and must resolve in
    both trees.
    """

    SHIPPED = (
        'scripts/batch_delivery.py',
        'scripts/delivery_risk.py',
        'templates/batch-delivery.md',
    )
    REPOSITORY_ONLY = (
        'tests/test_batch_delivery.py',
        'tests/test_delivery_risk.py',
    )

    def test_shipped_batch_assets_are_required_and_present(self):
        for rel in self.SHIPPED:
            with self.subTest(rel=rel):
                self.assertIn(rel, validate.REQUIRED)
                self.assertTrue((ROOT / rel).is_file(), f'{rel} is missing')

    def test_batch_tests_stay_repository_only(self):
        for rel in self.REPOSITORY_ONLY:
            with self.subTest(rel=rel):
                self.assertNotIn(rel, validate.REQUIRED)

    @unittest.skipUnless(UPSTREAM_CHECKOUT,
                         'repository-only tests are only checked in an upstream checkout')
    def test_batch_tests_are_present_in_an_upstream_checkout(self):
        for rel in self.REPOSITORY_ONLY:
            with self.subTest(rel=rel):
                self.assertTrue((ROOT / rel).is_file(), f'{rel} is missing')


class BatchDependencyContractConsistencyTests(unittest.TestCase):
    """Retired: the `local` batch-internal dependency limitation paragraph.

    `editions/local/master.md` no longer ships, so its wording assertions are
    retired with the edition. The assertion that still protects real task
    records stays: no core document may tell anyone to remove a recorded
    dependency, and the surviving contracts must still describe the in-batch
    `INTEGRATED` exception instead of silently dropping dependencies.
    """

    @unittest.skipUnless(UPSTREAM_CHECKOUT,
                         'repository-only contract consistency check')
    def test_batch_dependency_wording_never_authorizes_deleting_records(self):
        names = ('AGENTS.md', 'kit/orchestration.md', 'templates/batch-delivery.md')
        texts = {name: (ROOT / name).read_text(encoding='utf-8') for name in names}
        for name in names:
            self.assertTrue(texts[name].strip(), name)
            lowered = texts[name].lower()
            for forbidden in (
                    '删除任务记录中的依赖',
                    '从任务记录中删除依赖',
                    'remove the batch-internal dependency from the task record',
                    'omit the batch-internal dependency from the task record'):
                self.assertNotIn(forbidden.lower(), lowered, name)
        for name in ('kit/orchestration.md', 'templates/batch-delivery.md'):
            self.assertIn('批内', texts[name], name)
        self.assertIn('INTEGRATED', texts['kit/orchestration.md'])
        # AGENTS.md is the core contract and may not repeat every limitation,
        # but it must not instruct anyone to remove a real dependency.
        self.assertNotRegex(texts['AGENTS.md'],
                            r'(?i)(remove|delete|omit).{0,40}dependenc')



class TalkDNDLinkScanTests(unittest.TestCase):
    def test_local_books_and_generated_dirs_are_not_scanned(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            book = root / 'LetsPlay' / 'Adventures' / 'example' / 'index' / 'index.md'
            book.parent.mkdir(parents=True)
            book.write_text('[broken](missing.md)\n', encoding='utf-8')
            rulebook = root / 'LetsPlay' / 'Rules' / '2014' / 'example' / 'index' / 'index.md'
            rulebook.parent.mkdir(parents=True)
            rulebook.write_text('[broken](missing.md)\n', encoding='utf-8')
            generated = root / '.md' / 'example' / 'page.md'
            generated.parent.mkdir(parents=True)
            generated.write_text('[broken](missing.md)\n', encoding='utf-8')
            (root / 'README.md').write_text('[broken](missing.md)\n', encoding='utf-8')
            saved_readme = root / 'LetsPlay' / 'Saves' / 'README.md'
            saved_readme.parent.mkdir(parents=True)
            saved_readme.write_text('[broken](missing.md)\n', encoding='utf-8')
            errors, _ = validate.validate_kit(root)
            messages = '\n'.join(errors)
            self.assertIn('README.md: broken relative link: missing.md', messages)
            saves_readme = Path('LetsPlay', 'Saves', 'README.md').as_posix()
            self.assertIn(f'{saves_readme}: broken relative link: missing.md', messages)
            self.assertNotIn('LetsPlay/Adventures', messages)
            self.assertNotIn('LetsPlay\\Adventures', messages)
            self.assertNotIn('LetsPlay/Rules', messages)
            self.assertNotIn('LetsPlay\\Rules', messages)
            self.assertNotIn('.md/example', messages)
            self.assertNotIn('.md\\example', messages)

if __name__ == '__main__':
    unittest.main()
