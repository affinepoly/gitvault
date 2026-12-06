/**
 * Flow 9: port-forward check. A local TCP forward (127.0.0.1:<port> -> the dev instance) stands in
 * for an SSH/IDE port forward; the dev proxy should rewrite the server's public origin to the Host
 * the browser used, so avatars, links and API calls all stay on the forwarded origin.
 */
import net from 'node:net';
import { BASE, SLUG, check, step, type Session } from '../lib.ts';

const FORWARD_PORT = Number(process.env.GITVAULT_E2E_FORWARD_PORT ?? 9137);

interface Forward {
  close: () => Promise<void>;
}

function startForward(target: URL, port: number): Promise<Forward> {
  const sockets = new Set<net.Socket>();
  const server = net.createServer((client) => {
    const upstream = net.connect(Number(target.port || 80), target.hostname);
    sockets.add(client).add(upstream);
    client.on('close', () => sockets.delete(client));
    upstream.on('close', () => sockets.delete(upstream));
    client.pipe(upstream).pipe(client);
    const close = () => {
      client.destroy();
      upstream.destroy();
    };
    client.on('error', close);
    upstream.on('error', close);
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', () =>
      resolve({
        // Keep-alive connections would keep server.close() waiting: drop them first.
        close: () =>
          new Promise<void>((r) => {
            for (const sock of sockets) sock.destroy();
            server.close(() => r());
          }),
      }),
    );
  });
}

export async function forwardFlow(s: Session, token: string) {
  const { rec } = s;
  const target = new URL(BASE);
  const local = `http://127.0.0.1:${FORWARD_PORT}`;
  const server = await startForward(target, FORWARD_PORT);
  const savedBase = s.base;
  s.base = local;
  try {
    await s.newContext();
    const page = s.page;
    s.hosts.clear();
    const bodies: string[] = [];
    page.on('response', async (r) => {
      if (!r.url().includes('/api/') || !(r.headers()['content-type'] ?? '').includes('json')) return;
      try {
        bodies.push(`${r.url()} ${await r.text()}`);
      } catch {
        /* gone */
      }
    });

    await step(s, 'sign in through the forward', async () => {
      await s.signIn(token);
      await page.getByRole('heading', { name: 'Home', level: 1 }).waitFor();
    });

    const pages = ['/', `/${SLUG}`, `/${SLUG}/issues/1`, `/${SLUG}/pull/3`, '/dev', `/${SLUG}/releases`];
    for (const p of pages) {
      await step(s, `browse ${p} via ${local}`, async () => {
        await s.go(p);
        const imgs = await page.evaluate(() => Array.from(document.images).map((i) => ({ src: i.currentSrc || i.src, ok: i.complete && i.naturalWidth > 0 })));
        const badImgs = imgs.filter((i) => i.src.startsWith('http') && !i.src.startsWith(local));
        check(!badImgs.length, `images not on the forwarded origin: ${badImgs.map((i) => i.src).join(', ')}`);
        const broken = imgs.filter((i) => !i.ok && i.src);
        check(!broken.length, `broken images: ${broken.map((i) => i.src).join(', ')}`);
        const links = await page.evaluate((host) => Array.from(document.querySelectorAll('a[href]')).map((a) => (a as HTMLAnchorElement).href).filter((h) => h.includes(host)), target.host);
        check(!links.length, `links to ${target.host}: ${[...new Set(links)].slice(0, 5).join(', ')}`);
      });
    }

    await step(s, `no request left ${local}`, async () => {
      await rec.screenshot(page, 'forwarded-dashboard');
      const other = [...s.hosts].filter((h) => h !== `127.0.0.1:${FORWARD_PORT}`);
      check(!other.length, `the page contacted ${other.join(', ')}`);
    });

    await step(s, 'API bodies use the forwarded origin', async () => {
      const leaking = bodies.filter((b) => b.includes(target.host));
      check(bodies.length > 0, 'no API JSON seen');
      const where = leaking.map((b) => {
        const [url = '', ...rest] = b.split(' ');
        const body = rest.join(' ');
        const i = body.indexOf(target.host);
        return `${s.rel(url.replace(local, s.base))}: …${body.slice(Math.max(0, i - 60), i + 40)}…`;
      });
      check(!leaking.length, `${leaking.length} API responses still contain ${target.host}: ${where.join(' | ')}`);
    });

    await step(s, 'secure context on the forwarded origin', async () => {
      const secure = await page.evaluate(() => window.isSecureContext);
      rec.note(`window.isSecureContext on ${local}: ${secure}; on ${BASE}: false (crypto.subtle only exists in secure contexts)`);
    });
  } finally {
    s.base = savedBase;
    await s.ctx?.close();
    s.ctx = null;
    await server.close();
  }
}
