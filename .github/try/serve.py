"""A mail server for trying the Mail page: pymap (which keeps it all in memory), TLS in front, and some mail."""
import imaplib, os, socket, ssl, subprocess, sys, time
from email.message import EmailMessage
here = os.path.dirname(os.path.abspath(__file__))
cert, key = os.path.join(here, 'cert.pem'), os.path.join(here, 'key.pem')
subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '30', '-subj', '/CN=localhost', '-keyout', key, '-out', cert], check=True, capture_output=True)
# (A Mac can take half a minute to say what it's called.)
subprocess.Popen([sys.executable, '-c', "import socket, sys; socket.getfqdn = socket.gethostname = lambda *a: 'localhost'; from pymap.main import main; sys.exit(main())", '--no-service', 'admin', '--host', '127.0.0.1', '--port', '1144', 'dict', '--demo-user', 'ada@test.local', '--demo-password', 'letmein-letmein'])
for _ in range(100):
    try: socket.create_connection(('127.0.0.1', 1144)).close(); break
    except OSError: time.sleep(0.1)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(cert, key)
i = imaplib.IMAP4('127.0.0.1', 1144); i.login('ada@test.local', 'letmein-letmein')
now = time.time()
def put(n, subj, frm, text, html=None, att=None, flags='', box='INBOX'):
    m = EmailMessage(); m['Subject'] = subj; m['From'] = frm; m['To'] = 'Ada <ada@test.local>'; m['Date'] = time.strftime('%a, %d %b %Y %H:%M:%S +0000', time.gmtime(now - n * 4000))
    m.set_content(text)
    if html: m.add_alternative(html, subtype='html')
    if att: m.add_attachment(att, maintype='application', subtype='octet-stream', filename='Übersicht – plan.bin')
    r = i.append(box, flags, imaplib.Time2Internaldate(now - n * 4000), m.as_bytes()); assert r[0] == 'OK', r
for b in ('Sent', 'Trash', 'Archive'): i.create(b)
for n in range(130, 8, -1): put(n, f'Older message {n}', 'Old Friend <old@example.com>', f'Number {n}.', flags='\\Seen')
put(8, 'Grüße aus Köln – 你好', 'Jürgen Ä. <j@example.com>', 'Schöne Grüße.\n\nhttps://example.com/pfad?a=1&b=2\n')
put(5, 'A newsletter', 'News <n@example.com>', 'Plain.', '<html><head><style>h1{color:#c00}</style></head><body><h1>Hello</h1><script>document.title="ran"</script><p>With a <a href="https://example.com/">link</a> and a picture <img src="https://tracker.example/p.gif"></p></body></html>')
put(2, 'With a file', 'Files <f@example.com>', 'See attached.', att=bytes(range(256)) * 4000)
put(1, 'Sent one', 'Ada <ada@test.local>', 'I sent this.', box='Sent', flags='\\Seen')
i.logout()
import asyncio
async def pipe(r, w):
    try:
        while d := await r.read(65536):
            w.write(d); await w.drain()
    except (OSError, ssl.SSLError): pass
    w.close()
async def one(r, w):
    print('TLS', w.get_extra_info('ssl_object').version(), flush=True)
    r2, w2 = await asyncio.open_connection('127.0.0.1', 1144)
    await asyncio.gather(pipe(r, w2), pipe(r2, w))
async def main():
    s = await asyncio.start_server(one, '127.0.0.1', int(sys.argv[1]) if len(sys.argv) > 1 else 1994, ssl=c)
    print('ready after %.1f s' % (time.time() - now), flush=True); await s.serve_forever()
asyncio.run(main())
