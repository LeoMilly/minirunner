"""Opt-in, read-only MiniRunner status for a local Tailscale Serve proxy.

No network activity on import or when invoked without explicit serve options.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

SNAPSHOT = Path.home() / 'Library/Application Support/MiniRunner/work/snapshot.json'
PAGE = Path(__file__).with_name('index.html')
MAX_AGE = 120


def runner(data, now):
    unknown = {'state': 'unknown'}
    if not isinstance(data, dict):
        return unknown
    at = data.get('now_unix')
    if type(at) is not int or at <= 0 or at > now:
        return unknown
    if now - at > MAX_AGE:
        return {'state': 'stale', 'sample': at}
    flags = ('paused', 'draining')
    counts = ('active_slots', 'idle_slots', 'free_slots', 'concurrency_cap', 'max_concurrent')
    if not all(type(data.get(k)) is bool for k in flags):
        return unknown
    if not all(type(data.get(k)) is int and 0 <= data[k] <= 100000 for k in counts):
        return unknown
    metrics = (data.get('cpu_percent'), data.get('mem_used_percent'))
    if not all(type(x) in (float, int) and 0 <= x <= 100 for x in metrics):
        return unknown
    state = ('draining' if data['draining'] else 'paused' if data['paused'] else
             'attention' if data.get('docker_unavailable') is True or data.get('last_error') else 'monitoring')
    result = dict(state=state, sample=at, cpu=round(metrics[0]), memory=round(metrics[1]),
                busy=data['active_slots'], idle=data['idle_slots'], free=data['free_slots'],
                capacity=data['concurrency_cap'], maximum=data['max_concurrent'])
    hosted = data.get('hosted_jobs')
    queue_at = data.get('queue_sampled_at')
    if (isinstance(hosted, dict) and type(queue_at) is int
            and 0 < queue_at <= at and now - queue_at <= 60):
        result['queueSample'] = queue_at
        local = data.get('local_queued')
        if type(local) is int and 0 <= local <= 100000:
            result['localQueued'] = local
        for name in ('github', 'blacksmith'):
            jobs = hosted.get(name)
            if isinstance(jobs, dict) and all(type(jobs.get(k)) is int and 0 <= jobs[k] <= 100000
                                             for k in ('running', 'queued')):
                result[name] = {k: jobs[k] for k in ('running', 'queued')}
    return result


def status(path=SNAPSHOT):
    # Load and disk are independent of onboarding and the runner heartbeat.
    now = int(time.time())
    result = dict(version=1, checked=now, load=round(os.getloadavg()[0], 2),
                  cores=os.cpu_count() or 1, disk=shutil.disk_usage(Path.home()).free // 2**30)
    try:
        with path.open('rb') as source:
            raw = source.read(4 * 1024 * 1024 + 1)
        data = json.loads(raw) if len(raw) <= 4 * 1024 * 1024 else None
    except (OSError, ValueError, RecursionError):
        data = None
    result.update(runner(data, now))
    return result


def route(path, logins, allowed, read=status):
    # Tailscale Serve strips untrusted identity headers before adding its own.
    # Local processes are trusted; the listener must remain on loopback.
    if not allowed or logins != [allowed]:
        return 403, 'text/plain', b'Access denied'
    return content(path, read)


def content(path, read=status):
    if path == '/':
        return 200, 'text/html; charset=utf-8', PAGE.read_bytes()
    if path == '/status':
        return 200, 'application/json', json.dumps(read(), allow_nan=False).encode()
    return 404, 'text/plain', b'Not found'


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.respond(*route(self.path, self.headers.get_all('Tailscale-User-Login'),
                            self.server.allowed))

    def respond(self, code, kind, body):
        self.send_response(code)
        self.send_header('Content-Type', kind)
        self.send_header('Cache-Control', 'no-store')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('Referrer-Policy', 'no-referrer')
        self.send_header('Content-Security-Policy',
                         "default-src 'none'; connect-src 'self'; style-src 'unsafe-inline'; "
                         "script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'")
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--serve', action='store_true', required=True)
    parser.add_argument('--allow-login', required=True)
    args = parser.parse_args()
    if not args.allow_login.strip():
        parser.error('Specify one authorized Tailscale login')
    with HTTPServer(('127.0.0.1', 8765), Handler) as server:
        server.allowed = args.allow_login.strip()
        server.serve_forever()
