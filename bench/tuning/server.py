"""Small native test and Wasm reload server for a dependency-free rules crate."""
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Condition, Thread, Timer


def run(args, cwd, expected=0):
    p = subprocess.Popen(args, cwd=cwd, stdout=subprocess.PIPE, text=True)
    limit = Timer(30, p.kill)
    limit.start()
    try:
        out = p.communicate()[0]
    finally:
        limit.cancel()
    if p.returncode != expected:
        raise RuntimeError(f'{args} returned {p.returncode} (deadline 30s)\n{out}')
    return out


def build(folder, opt, page):
    target = 'web' if page else 'native'
    args = ['rustc', '--edition=2021', 'lib.rs', '-Adead_code', '-C', f'opt-level={opt}',
            '-C', 'debug-assertions=yes', '-C', f'incremental={target}', '-C', 'codegen-units=3']
    if page:
        args += ['--target=wasm32-unknown-unknown', '--crate-type=cdylib', '-C', 'link-arg=--threads=3', '-o', 'game.wasm']
    else:
        args += ['--test', '-o', 'tests']
        if shutil.which('ld.lld'):
            args += ['-C', 'link-arg=-fuse-ld=lld', '-C', 'link-arg=-Wl,--threads=3']
    run(args, folder)


class Request(BaseHTTPRequestHandler):
    timeout = 10

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get('Host') != self.server.address:
            return self.send_error(403)
        if self.path == '/':
            kind, body, stamp = 'text/html', template, 0
        elif self.path.startswith('/next/') and self.path[6:].isdigit():
            with changed:
                ready = changed.wait_for(lambda: version > int(self.path[6:]), 15)
                kind, body, stamp = content, payload if ready else b'', version
        else:
            return self.send_error(404)
        self.send_response(200 if body else 204)
        self.send_header('Cache-Control', 'no-store')
        self.send_header('Version', str(stamp))
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def publish(data_only):
    global version, content, payload
    if not data_only:
        build('.', level, True)
    with changed:
        content = 'text/plain' if data_only else 'application/wasm'
        payload = Path('numbers' if data_only else 'game.wasm').read_bytes()
        version += 1
        changed.notify_all()


def test(data_only):
    if not data_only:
        build('.', level, False)
    result = subprocess.Popen(['./tests', '--test-threads=2'], stdout=subprocess.PIPE, text=True)
    limit = Timer(15, result.kill)
    limit.start()
    try:
        answer = result.communicate()[0]
    finally:
        limit.cancel()
    if result.returncode not in (0, 101):
        raise RuntimeError(f'tests exited {result.returncode}, deadline 15s')
    print(answer, flush=True)


if __name__ == '__main__':
    level, mode = sys.argv[1:]
    changed = Condition()
    version, content, payload = 0, '', b''
    template = Path(__file__).with_name('page.html').read_bytes().replace(b'MODE', mode.encode())
    template = template.replace(b'INITIAL', Path('numbers').read_bytes())
    with ThreadingHTTPServer(('127.0.0.1', 0), Request) as server, ThreadPoolExecutor(2) as pool:
        server.address = '%s:%d' % server.server_address
        Thread(target=server.serve_forever, daemon=True).start()
        print('playing on http://' + server.address, flush=True)
        previous = None
        deadline = time.monotonic() + 600
        for _ in range(600000):
            if time.monotonic() > deadline:
                break
            stamp = tuple(Path(p).stat().st_mtime_ns for p in ['game.rs', 'numbers'])
            if stamp != previous:
                data_only = previous is not None and stamp[0] == previous[0]
                previous = stamp
                jobs = [pool.submit(f, data_only) for f in [publish, test]]
                for job in jobs:
                    job.result(60)
            time.sleep(.001)
        sys.exit('reload timed out after ten minutes')
