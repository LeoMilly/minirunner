"""Short-lived, read-only browser check on the Mac's Tailscale IPv4 interface."""
import argparse
import ipaddress
import json
import re
import socket
import subprocess
import time
from http.server import HTTPServer

import bridge

CLI = '/Applications/Tailscale.app/Contents/MacOS/Tailscale'
PORT = 8765
IP_BOUND_IF = 25  # Darwin netinet/in.h


def tailscale(*args):
    result = subprocess.run([CLI, *args], capture_output=True, check=True, timeout=4)
    return json.loads(result.stdout)


def select(network, addresses, pinned=None):
    host = network['Self']
    user = host.get('UserID')
    if network['BackendState'] != 'Running' or not user or host.get('Tags') or not network['TUN']:
        raise ValueError('A signed-in Tailscale tunnel is required')
    peers = {}
    for ip in addresses:
        if ipaddress.ip_address(ip) not in ipaddress.ip_network('100.64.0.0/10'):
            raise ValueError('Use a peer Tailscale IPv4 address')
        matches = [n for n in network['Peer'].values() if ip in n['TailscaleIPs']]
        if len(matches) != 1:
            raise ValueError('Unknown peer')
        node = matches[0]
        if node.get('UserID') != user or node.get('Tags') or not node.get('ID'):
            raise ValueError('Peers must belong to this user')
        peers[ip] = (node['ID'], user, node['OS'])
    if len(peers) != 2 or {p[2] for p in peers.values()} != {'macOS', 'iOS'}:
        raise ValueError('Select one Mac and one iPhone')
    if pinned is not None and tuple([host.get('ID')] + [peers[ip][0] for ip in addresses]) != pinned:
        raise ValueError('A device has changed since setup. Review the selected Tailscale devices.')
    return peers


def authorized(peers, ip, lookup=tailscale):
    if ip not in peers:
        return False
    stable, user, _ = peers[ip]
    try:
        identity = lookup('whois', '--json', ip)
        node = identity['Node']
        return (node['StableID'] == stable and node['User'] == user
                and identity['UserProfile']['ID'] == user and not node.get('Tags')
                and ip + '/32' in node['Addresses'])
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError):
        return False


def tunnel(ip):
    interfaces = subprocess.check_output(['/sbin/ifconfig'], text=True, timeout=4)
    for block in re.split(r'(?m)(?=^\w+: flags=)', interfaces):
        name = block.partition(':')[0]
        if re.fullmatch(r'utun\d+', name) and f'inet {ip} --> {ip} ' in block:
            return socket.if_nametoindex(name)
    raise ValueError('No matching Tailscale tunnel')


class CheckHandler(bridge.Handler):
    def do_GET(self):
        if (self.headers.get_all('Host') != [self.server.host]
                or self.headers.get('Sec-Fetch-Site', 'none') not in ('same-origin', 'none')):
            self.respond(403, 'text/plain', b'Access denied')
            return
        code, kind, body = bridge.content(self.path)
        self.respond(code, kind, body)
        if self.path == '/status' and code == 200:
            device = self.server.peers[self.client_address[0]][2]
            if device not in self.server.confirmed:
                print(device, 'received the status response', flush=True)
                self.server.confirmed.add(device)


class CheckServer(HTTPServer):
    def verify_request(self, request, address):
        request.settimeout(4)
        return authorized(self.peers, address[0])


def check(addresses, *, pinned=None, verify_only=False):
    network = tailscale('status', '--json')
    peers = select(network, addresses, pinned)
    if not all(authorized(peers, ip) for ip in peers):
        raise ValueError('Cannot confirm peer identities')
    ip = next(ip for ip in network['Self']['TailscaleIPs']
              if ipaddress.ip_address(ip) in ipaddress.ip_network('100.64.0.0/10'))
    interface = tunnel(ip)
    if verify_only:
        print('Verified the local tunnel and both remote device identities. No listener started.')
        return
    with CheckServer((ip, PORT), CheckHandler, bind_and_activate=False) as server:
        server.socket.setsockopt(socket.IPPROTO_IP, IP_BOUND_IF, interface)
        server.host = f'{ip}:{PORT}'
        server.peers = peers
        server.confirmed = set()
        server.server_bind()
        server.server_activate()
        server.timeout = 1
        print(f'MacBook과 iPhone의 Safari 주소창에 입력하세요. http://{server.host}/', flush=True)
        print('두 기기에서 상태를 확인하거나 15분이 지나면 닫힙니다. 바로 종료하려면 Ctrl-C를 누르세요.', flush=True)
        deadline = time.monotonic() + 900
        while time.monotonic() < deadline and len(server.confirmed) < 2:
            server.handle_request()
        print('Closed. Confirmed devices:', sorted(server.confirmed), flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--peers', nargs=2, required=True, metavar=('MAC_IP', 'IPHONE_IP'))
    parser.add_argument('--verify-only', action='store_true',
                        help='Verify the tunnel and peer identities without opening a port')
    args = parser.parse_args()
    check(args.peers, verify_only=args.verify_only)
