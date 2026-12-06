"""Stand policy setup uses the public versioned management contract."""
from contextlib import redirect_stderr
import copy
import hashlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import factory_triage_setup as triage
import factory_delivery_setup as delivery


class PolicyManagement:
    """Finite external Server adapter; reads expose only published policy versions."""
    def __init__(self, project, permissions):
        self.project = project
        self.records = {}
        self.replays = {}
        self.launch = self.publish('launch', str(uuid.uuid4()), {
            'name': 'Standard', 'allow_manual': True, 'allow_automatic_source': True})
        self.access = self.publish('access', str(uuid.uuid4()), {'name': 'Standard', 'permissions': permissions})
        self.defaults = {'project_id': project, 'version': 1,
            'launch_policy': self.launch['policy']['reference'], 'access_profile': self.access['policy']['reference']}

    def publish(self, kind, identity, definition):
        versions = self.records.setdefault((kind, identity), [])
        reference = {'project_id': self.project, 'id': identity, 'version': len(versions) + 1,
            'digest': hashlib.sha256(json.dumps(definition, sort_keys=True).encode()).hexdigest()}
        record = {'kind': kind, 'policy': {'reference': reference, 'definition': copy.deepcopy(definition)}}
        versions.append(record)
        return copy.deepcopy(record)

    def get(self, path):
        if path.endswith('/defaults'):
            return {'defaults': copy.deepcopy(self.defaults)}
        if '/versions/' in path:
            parts = path.split('?')[0].split('/')
            return {'policy': copy.deepcopy(self.records[(parts[-4], parts[-3])][int(parts[-1]) - 1])}
        return {'items': [{'name': records[-1]['policy']['definition']['name'],
            'reference': {'kind': kind, 'reference': records[-1]['policy']['reference']}}
            for (kind, _), records in self.records.items()], 'next_cursor': None}

    def post(self, path, key, body):
        replay = (path, key)
        if replay in self.replays:
            previous, result = self.replays[replay]
            assert previous == body, 'Idempotency key reused with different content'
            return copy.deepcopy(result)
        if path.endswith('/provision'):
            result = {'created': True, 'disposition': 'applied', 'unresolved': [],
                'provisioning': {'standard_access': self.access['policy']['reference']},
                'defaults': copy.deepcopy(self.defaults)}
        elif path.endswith('/defaults'):
            assert body['expected_version'] == self.defaults['version']
            self.defaults = {'project_id': self.project, 'version': self.defaults['version'] + 1,
                'launch_policy': body['launch_policy'], 'access_profile': body['access_profile']}
            result = {'defaults': copy.deepcopy(self.defaults)}
        elif path.endswith('/validate'):
            result = {'policy': {'kind': body['kind'], 'policy': {'definition': body['definition']}}}
        else:
            versions = self.records.get((body['kind'], body['id']), [])
            assert body['expected_current'] == (versions[-1]['policy']['reference'] if versions else None)
            result = {'disposition': 'applied',
                'policy': self.publish(body['kind'], body['id'], body['definition'])}
        self.replays[replay] = copy.deepcopy((body, result))
        return copy.deepcopy(result)


@unittest.skipUnless(os.name == 'posix', 'private stand catalogs require POSIX ownership')
class FactoryStandPoliciesTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.catalog = Path(temporary.name) / 'catalog.json'
        self.access_receipts = Path(temporary.name) / 'delivery-access'
        self.project, self.namespace = str(uuid.uuid4()), uuid.uuid4()
        self.permissions = {'mounts': [{'root': '/octacity/protected', 'mode': 'read_only'}],
            'secret_profiles': ['triage-model', 'triage-mcp']}
        self.installed = {'projects': [{'project_id': self.project, 'references': [{
            'kind': 'permission_ceiling', 'alias': 'triage-ceiling',
            'reference': {'identity': 'triage-ceiling', 'version': 'v1', 'digest': 'a' * 64}}]}]}
        self.catalog.write_text(json.dumps(self.installed))
        self.catalog.chmod(0o600)
        self.client = PolicyManagement(self.project, self.permissions)
        self.base = f'/api/v1/projects/{self.project}/factory-policies'

    def test_provisioning_names_triage_access_and_preserves_the_standard_launch(self):
        launch = copy.deepcopy(self.client.launch)
        original_access = copy.deepcopy(self.client.access)
        receipt = triage.provision_project_policies(self.client, self.project, self.namespace, self.catalog)
        policies = self.client.get(self.base)['items']
        self.assertEqual({(x['reference']['kind'], x['name']) for x in policies},
            {('launch', 'Standard'), ('access', 'Triage')})
        access = next(x['reference']['reference'] for x in policies if x['reference']['kind'] == 'access')
        self.assertEqual(access['id'], original_access['policy']['reference']['id'])
        record = self.client.get(f"{self.base}/access/{access['id']}/versions/{access['version']}")['policy']
        self.assertEqual(record['policy']['definition']['permissions'], self.permissions)
        self.assertEqual(receipt['defaults']['access_profile'], access)
        self.assertEqual(self.client.get(self.base + '/defaults')['defaults']['launch_policy'], launch['policy']['reference'])
        self.assertEqual(self.client.get(f"{self.base}/access/{access['id']}/versions/1")['policy'], original_access)

    def test_provisioning_does_not_select_an_operator_modified_triage_version(self):
        original_defaults = copy.deepcopy(self.client.defaults)
        self.client.publish('access', self.client.access['policy']['reference']['id'], {
            'name': 'Triage', 'permissions': {'secret_profiles': ['operator-credential']}})
        triage.provision_project_policies(self.client, self.project, self.namespace, self.catalog)
        self.assertEqual(self.client.get(self.base + '/defaults')['defaults'], original_defaults)

    def test_installer_upgrades_only_its_original_triage_permissions_and_retains_history(self):
        writer = {'identity': 'stand.issue-fields', 'version': 'v1',
            'digest': hashlib.sha256(b'stand.issue-fields').hexdigest()}
        original = copy.deepcopy(self.client.access)
        triage.provision_project_policies(self.client, self.project, self.namespace, self.catalog)
        previous = copy.deepcopy(self.client.defaults)
        installed = self.installed['projects'][0]['references'][0]
        installed['metadata'] = {'permission_declarations': {**self.permissions, 'plugins': [writer],
            'secret_profiles': list(reversed(self.permissions['secret_profiles']))}}
        self.catalog.write_text(json.dumps(self.installed))
        receipt = triage.provision_project_policies(self.client, self.project, self.namespace, self.catalog)
        current = receipt['defaults']['access_profile']
        self.assertGreater(current['version'], previous['access_profile']['version'])
        record = self.client.get(f"{self.base}/access/{current['id']}/versions/{current['version']}")
        self.assertEqual(record['policy']['policy']['definition']['permissions']['plugins'], [writer])
        self.assertEqual(record['policy']['policy']['definition']['permissions']['secret_profiles'], self.permissions['secret_profiles'])
        self.assertEqual(self.client.get(f"{self.base}/access/{current['id']}/versions/1")['policy'], original)
        triage.provision_project_policies(self.client, self.project, self.namespace, self.catalog)
        self.assertEqual(self.client.defaults, receipt['defaults'])

    def test_provisioning_preserves_an_operator_rename_even_with_unchanged_permissions(self):
        triage.provision_project_policies(self.client, self.project, self.namespace, self.catalog)
        current = self.client.publish('access', self.client.access['policy']['reference']['id'], {
            'name': 'Standard', 'permissions': self.permissions})
        before = copy.deepcopy(self.client.defaults)
        triage.provision_project_policies(self.client, self.project, self.namespace, self.catalog)
        self.assertEqual(self.client.get(self.base + '/defaults')['defaults'], before)
        self.assertEqual(self.client.records[('access', current['policy']['reference']['id'])][-1], current)

    def test_delivery_adopts_existing_equivalent_permissions_without_republishing(self):
        plugins = [{'identity': name, 'version': 'v1', 'digest': digit * 64}
            for name, digit in [('codex', '1'), ('shell', '2')]]
        self.client.publish('access', str(uuid.uuid4()), {'name': 'Delivery', 'permissions': {'plugins': plugins}})
        self.installed['projects'][0]['references'].append({'kind': 'permission_ceiling',
            'alias': 'delivery-ceiling-reviewed', 'reference': triage._reference('delivery-ceiling-reviewed'),
            'metadata': {'permission_declarations': {'plugins': [dict(reversed(list(p.items())))
                for p in reversed(plugins)]}}})
        self.catalog.write_text(json.dumps(self.installed))
        before, defaults = self.client.get(self.base), self.client.get(self.base + '/defaults')
        delivery.provision_access_profile(self.client, self.project, self.namespace, self.catalog, self.access_receipts)
        self.assertEqual(self.client.get(self.base), before)
        self.assertEqual(self.client.get(self.base + '/defaults'), defaults)

    def test_delivery_only_advances_unmodified_installer_permissions(self):
        from unittest.mock import patch
        from bootstrap_local_stand import TransportError

        identity = str(uuid.uuid5(self.namespace, 'stand-delivery-access'))
        self._delivery_ceiling(300000)
        self._delivery_ceiling(420000)
        self.assertEqual(self.client.records[('access', identity)][-1]['policy']['definition']['permissions'],
            {'resources': {'elapsed_millis': 420000}})
        publish = self.client.post
        def lose_publication_response(path, key, draft):
            result = publish(path, key, draft)
            if path == self.base and draft['definition']['permissions']['resources']['elapsed_millis'] == 480000:
                raise TransportError('lost accepted response')
            return result
        with patch.object(self.client, 'post', side_effect=lose_publication_response):
            with self.assertRaises(TransportError):
                self._delivery_ceiling(480000)
        self.assertEqual(self.client.records[('access', identity)][-1]['policy']['definition']['permissions'],
            {'resources': {'elapsed_millis': 480000}})
        self._delivery_ceiling(560000)
        self.assertEqual(self.client.records[('access', identity)][-1]['policy']['definition']['permissions'],
            {'resources': {'elapsed_millis': 560000}})
        manual = self.client.publish('access', identity, {'name': 'Delivery',
            'permissions': {'resources': {'elapsed_millis': 210000}}})
        self._delivery_ceiling(600000)
        self._delivery_ceiling(600000)
        self.assertEqual(self.client.records[('access', identity)][-1], manual)
        restored = self.client.publish('access', identity, {'name': 'Delivery',
            'permissions': {'resources': {'elapsed_millis': 300000}}})
        self._delivery_ceiling(720000)
        self.assertEqual(self.client.records[('access', identity)][-1], restored,
            'an operator can intentionally restore an earlier installer value under a new policy version')

    def test_delivery_explains_a_legacy_access_limit_without_overwriting_the_profile(self):
        identity = str(uuid.uuid5(self.namespace, 'stand-delivery-access'))
        legacy = {'kind': 'access', 'id': identity, 'expected_current': None,
                  'definition': {'name': 'Delivery', 'permissions': {'resources': {'elapsed_millis': 300000}}}}
        triage.publish_access_profile(self.client, self.base, self.namespace, legacy)
        original = copy.deepcopy(self.client.records[('access', identity)])
        defaults = self.client.get(self.base + '/defaults')
        message = io.StringIO()
        with redirect_stderr(message):
            self._delivery_ceiling(420000)
        self.assertIn('Delivery v1', message.getvalue())
        self.assertIn('elapsed_millis requires 420000, available 300000', message.getvalue())
        self.assertIn('Factory settings → Access profiles', message.getvalue())
        self.assertEqual(self.client.records[('access', identity)], original)
        self.assertEqual(self.client.get(self.base + '/defaults'), defaults)
        self.assertFalse(self.access_receipts.exists())

    def test_delivery_preserves_the_competing_head_if_stale_publication_no_longer_validates(self):
        from unittest.mock import patch
        from bootstrap_local_stand import HttpStatusError, TransportError

        identity = str(uuid.uuid5(self.namespace, 'stand-delivery-access'))
        self._delivery_ceiling(300000)
        post = self.client.post
        def drop_unaccepted_request(path, key, draft):
            if path == self.base and draft['definition']['permissions']['resources']['elapsed_millis'] == 420000:
                raise TransportError('request did not reach the server')
            return post(path, key, draft)
        with patch.object(self.client, 'post', side_effect=drop_unaccepted_request):
            with self.assertRaises(TransportError):
                self._delivery_ceiling(420000)
        self.assertEqual(len(self.client.records[('access', identity)]), 1)
        manual = self.client.publish('access', identity, {'name': 'Delivery',
            'permissions': {'resources': {'elapsed_millis': 420000}}})
        def reject_obsolete_request(path, key, draft):
            if path == self.base:
                self.assertEqual(draft['expected_current']['version'], 1)
                self.assertEqual(draft['definition'], manual['policy']['definition'])
                raise HttpStatusError('publish access profile', 422)
            return post(path, key, draft)
        with patch.object(self.client, 'post', side_effect=reject_obsolete_request):
            self._delivery_ceiling(600000)
        self.assertEqual(self.client.records[('access', identity)][-1], manual)

    def _delivery_ceiling(self, elapsed):
        alias = f'delivery-ceiling-{elapsed}'
        permissions = {'resources': {'elapsed_millis': elapsed}}
        self.installed['projects'][0]['references'].append({'kind': 'permission_ceiling', 'alias': alias,
            'reference': triage._reference(alias), 'metadata': {'permission_declarations': permissions}})
        self.catalog.write_text(json.dumps(self.installed))
        delivery.provision_access_profile(self.client, self.project, self.namespace, self.catalog, self.access_receipts)

class CommonIssueWriterCeilingTests(unittest.TestCase):
    def test_common_writer_cannot_expand_an_existing_reviewed_project_ceiling(self):
        project = str(uuid.uuid4())
        catalog = {"projects": [{"project_id": project, "references": [{
            "kind": "permission_ceiling", "alias": triage._INSTALLED_ACCESS_DEFAULT,
            "reference": {"identity": "reviewed", "version": "v1", "digest": "a" * 64},
            "metadata": {"permission_declarations": {"plugins": []}},
        }]}]}
        original = copy.deepcopy(catalog)
        with self.assertRaisesRegex(ValueError, "reviewed Project ceiling"):
            triage.install_issue_classification(catalog, project)
        self.assertEqual(catalog, original, "installation must not invent a wider ceiling or legacy alias")
