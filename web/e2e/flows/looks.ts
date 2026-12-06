/** Flow 10: light and dark mode on key pages, and a 390 px mobile viewport (screenshots + overflow checks). */
import { SLUG, check, step, type Session } from '../lib.ts';

const KEY_PAGES = ['/', `/${SLUG}`, `/${SLUG}/pull/3`];
const MOBILE_PAGES = ['/', `/${SLUG}/issues/1`, `/${SLUG}/pull/3`];

const luminance = (rgb: string) => {
  const [r, g, b] = (rgb.match(/\d+/g) ?? ['0', '0', '0']).map(Number) as [number, number, number];
  return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
};

export async function looksFlow(s: Session, token: string) {
  const { rec } = s;
  for (const scheme of ['light', 'dark'] as const) {
    await s.newContext({ colorScheme: scheme });
    await s.signIn(token);
    for (const p of KEY_PAGES) {
      await step(s, `${scheme} ${p}`, async () => {
        await s.go(p);
        await rec.screenshot(s.page, `${scheme}-${p}`);
        const info = await s.page.evaluate(() => ({
          mode: document.documentElement.getAttribute('data-color-mode'),
          bg: getComputedStyle(document.body).backgroundColor,
          fg: getComputedStyle(document.body).color,
        }));
        const l = luminance(info.bg);
        check(scheme === 'dark' ? l < 0.3 : l > 0.7, `body background ${info.bg} does not look ${scheme} (data-color-mode=${info.mode})`);
        // Boxes that stay white in dark mode (hard-coded colours).
        if (scheme === 'dark') {
          const white = await s.page.evaluate(() =>
            Array.from(document.querySelectorAll('main *'))
              .filter((e) => {
                const r = e.getBoundingClientRect();
                return r.width > 40 && r.height > 16 && getComputedStyle(e).backgroundColor === 'rgb(255, 255, 255)';
              })
              .slice(0, 5)
              .map((e) => `${e.tagName.toLowerCase()}.${String((e as HTMLElement).className).split(' ')[0]}`),
          );
          check(!white.length, `white boxes in dark mode: ${white.join(', ')}`);
        }
      });
    }
  }

  await s.newContext({ width: 390, height: 844 });
  await s.signIn(token);
  for (const p of MOBILE_PAGES) {
    await step(s, `mobile 390px ${p}`, async () => {
      await s.go(p);
      await rec.screenshot(s.page, `mobile-${p}`);
      const o = await s.page.evaluate(() => {
        const vw = document.documentElement.clientWidth;
        const wide = Array.from(document.querySelectorAll('body *'))
          .filter((e) => e.getBoundingClientRect().right > vw + 2 && getComputedStyle(e).position !== 'fixed')
          .filter((e) => !e.closest('[style*="overflow"], pre, table, [role=grid]'))
          .slice(0, 5)
          .map((e) => `${e.tagName.toLowerCase()}.${String((e as HTMLElement).className).split(' ')[0]} (${Math.round(e.getBoundingClientRect().right)}px)`);
        return { scrollWidth: document.documentElement.scrollWidth, vw, wide };
      });
      check(o.scrollWidth <= o.vw + 2, `page scrolls sideways at 390 px (scrollWidth ${o.scrollWidth}); widest: ${o.wide.join(', ')}`);
    });
  }
}
