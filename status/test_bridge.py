import contextlib
import io
import json
import socket
from types import SimpleNamespace
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import bridge
import device_check

SAMPLE = dict(now_unix=990, paused=False, draining=False, active_slots=1, idle_slots=0,
              free_slots=2, concurrency_cap=3, max_concurrent=4,
              cpu_percent=33.2, mem_used_percent=65.6, last_error=None)


class Tests(unittest.TestCase):
    def test_device_check(self):
        ip, phone = '100.64.0.1', '100.64.0.2'
        network = {'Self': {'UserID': 9, 'ID': 'server'}, 'BackendState': 'Running', 'TUN': True, 'Peer': {
            'a': dict(ID='mac', OS='macOS', UserID=9, TailscaleIPs=[ip]),
            'b': dict(ID='phone', OS='iOS', UserID=9, TailscaleIPs=[phone])}}
        peers = device_check.select(network, [ip, phone])
        pins = ('server', 'mac', 'phone')
        self.assertEqual(device_check.select(network, [ip, phone], pins), peers)
        for changed in [('other', 'mac', 'phone'), ('server', 'new', 'phone'), ('server', 'mac', 'new')]:
            with self.assertRaises(ValueError):
                device_check.select(network, [ip, phone], changed)
        with patch.object(device_check, 'tailscale', return_value=network), patch.object(
                device_check, 'CheckServer', side_effect=AssertionError('must not bind')):
            with self.assertRaises(ValueError):
                device_check.check([ip, phone], pinned=('server', 'other', 'phone'))
        self.assertFalse(device_check.authorized(peers, '127.0.0.1', self.fail))
        self.assertFalse(device_check.authorized(peers, '100.64.0.3', self.fail))
        identity = dict(Node=dict(StableID='mac', User=9, Addresses=[ip + '/32']), UserProfile=dict(ID=9))
        self.assertTrue(device_check.authorized(peers, ip, lambda *args: identity))
        for change in (dict(StableID='other'), dict(User=10), dict(Tags=['tag:ci']), dict(Addresses=[])):
            bad = dict(identity, Node=dict(identity['Node'], **change))
            self.assertFalse(device_check.authorized(peers, ip, lambda *args: bad))
        network['Peer']['b']['UserID'] = 10
        with self.assertRaises(ValueError):
            device_check.select(network, [ip, phone])

    def test_two_device_http_check(self):
        ip = '100.64.0.1'
        server = SimpleNamespace(host='100.64.0.3:8765', confirmed=set(),
                                 peers={ip: ('mac', 9, 'macOS')})

        def get(path, host=server.host, site='none'):
            client, reader = socket.socketpair()
            with client, reader:
                client.settimeout(1)
                reader.settimeout(1)
                headers = f'GET {path} HTTP/1.0\r\nHost: {host}\r\nSec-Fetch-Site: {site}\r\n\r\n'
                client.sendall(headers.encode('ascii'))
                serve = bridge.content
                with contextlib.redirect_stdout(io.StringIO()), patch.object(
                        bridge, 'content', lambda path: serve(path, lambda: {'version': 1})):
                    device_check.CheckHandler(reader, (ip, 1000), server)
                reader.shutdown(socket.SHUT_WR)
                with client.makefile('rb') as response:
                    return response.read()

        self.assertIn(b'403 Forbidden', get('/status', host='other.example'))
        self.assertIn(b'403 Forbidden', get('/status', site='cross-site'))
        self.assertIn(b'404 Not Found', get('/snapshot.json'))
        self.assertIn(b'200 OK', get('/'))
        self.assertFalse(server.confirmed)
        report = get('/status', site='same-origin')
        self.assertIn(b'200 OK', report)
        self.assertIn(b'Cache-Control: no-store', report)
        self.assertEqual(server.confirmed, {'macOS'})

    def test_fresh_provider_counts_only(self):
        data = dict(SAMPLE, queue_sampled_at=950, local_queued=3, hosted_jobs=dict(github=dict(queued=1, running=2, repo='hidden'),
                                            blacksmith=dict(queued='hidden', running=1)))
        report = bridge.runner(data, 1000)
        self.assertEqual(report['queueSample'], 950)
        self.assertEqual(report['localQueued'], 3)
        self.assertNotIn('localQueued', bridge.runner(dict(data, local_queued='hidden'), 1000))
        self.assertEqual(report['github'], dict(queued=1, running=2))
        self.assertNotIn('blacksmith', report)
        self.assertNotIn('hidden', json.dumps(report))
        self.assertNotIn('github', bridge.runner(data, 1011))
        for stamp in [None, '950', True, 1001, 991, 939]:
            self.assertNotIn('github', bridge.runner(dict(data, queue_sampled_at=stamp), 1000))

    def test_allowlist(self):
        private = dict(config='hidden', workers=['hidden'], credentials='hidden',
                       last_error='hidden', repositories=['hidden'])
        data = bridge.runner({**SAMPLE, **private}, 1000)
        self.assertEqual(data['state'], 'attention')
        self.assertNotIn('hidden', json.dumps(data))
        self.assertEqual(set(data), set('state sample cpu memory busy idle free capacity maximum'.split()))

    def test_states(self):
        self.assertEqual(bridge.runner(SAMPLE, 1000)['state'], 'monitoring')
        offline = dict(SAMPLE, docker_unavailable=True, free_slots=0)
        self.assertEqual(bridge.runner(offline, 1000)['state'], 'attention')
        self.assertEqual(bridge.runner(dict(offline, paused=True), 1000)['state'], 'paused')
        self.assertEqual(bridge.runner(dict(offline, docker_unavailable=False), 1000)['state'], 'monitoring')
        self.assertNotIn('docker_unavailable', bridge.runner(offline, 1000))
        self.assertEqual(bridge.runner(dict(SAMPLE, paused=True), 1000)['state'], 'paused')
        self.assertEqual(bridge.runner(dict(SAMPLE, draining=True), 1000)['state'], 'draining')
        self.assertEqual(bridge.runner(SAMPLE, 1111), dict(state='stale', sample=990))
        for data in (None, [], {}, dict(SAMPLE, active_slots='hidden'), dict(SAMPLE, now_unix=1010),
                     dict(SAMPLE, cpu_percent=float('nan'))):
            self.assertEqual(bridge.runner(data, 1000), dict(state='unknown'))

    def test_private_routes(self):
        for login in (None, [], ['wrong'], ['test','test']):
            self.assertEqual(bridge.route('/status', login, 'test', self.fail)[0], 403)
        for path in ('/snapshot.json', '/status?token=example', '/stop', '/../'):
            self.assertEqual(bridge.route(path, ['test'], 'test', self.fail)[0], 404)
        self.assertEqual(bridge.route('/', ['test'], 'test', self.fail)[0], 200)
        self.assertEqual(bridge.route('/status', ['test'], 'test', lambda: {})[2], b'{}')

    @patch('bridge.time.time', return_value=1000)
    def test_independent_host(self, _):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'snapshot.json'
            self.assertEqual(bridge.status(path)['state'], 'unknown')
            path.write_text('{')
            self.assertIn('disk', bridge.status(path))
            path.write_text(json.dumps(SAMPLE))
            self.assertEqual(bridge.status(path)['busy'], 1)


if __name__ == '__main__':
    unittest.main()
