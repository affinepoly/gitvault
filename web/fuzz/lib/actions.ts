/**
 * Actions: serialisable steps (JSON in repro files) and their execution. Element targets are
 * descriptors (tag, role, name, href, index among equal descriptors, CSS path fallback), resolved
 * the same way when generated and when replayed.
 */
import type { Page } from 'playwright';
import type { ApiRule } from './apimut.ts';
import { payload } from './payloads.ts';
import type { Session } from './session.ts';

export interface Target {
  tag: string;
  role: string;
  name: string;
  href: string;
  type: string;
  /** Index among visible candidates with the same tag/role/name/href. */
  nth: number;
  css: string;
  /** True when the target sits inside an open modal dialog / overlay. */
  inOverlay: boolean;
  /** Generation hints (not used to resolve): enclosing form/dialog, and whether in the top bar. */
  scope?: string;
  header?: boolean;
}

export type Action =
  | { a: 'goto'; route: string }
  | { a: 'click'; t: Target }
  | { a: 'type'; t: Target; p: string; enter?: boolean; append?: boolean }
  | { a: 'check'; t: Target }
  | { a: 'select'; t: Target; index: number }
  | { a: 'press'; keys: string[] }
  | { a: 'escape' }
  | { a: 'back' }
  | { a: 'forward' }
  | { a: 'reload' }
  | { a: 'resize'; width: number }
  | { a: 'theme'; mode: 'light' | 'dark' | 'auto' }
  | { a: 'scroll'; y: number }
  | { a: 'api'; rule: ApiRule | null }
  | { a: 'wait'; ms: number };

export function describe(x: Action): string {
  switch (x.a) {
    case 'goto':
      return `goto ${x.route.length > 140 ? `${x.route.slice(0, 140)}…` : x.route}`;
    case 'click':
    case 'check':
      return `${x.a} ${tdesc(x.t)}`;
    case 'type':
      return `type ${x.p}${x.append ? ' (append)' : ''}${x.enter ? ' + Enter' : ''} into ${tdesc(x.t)}`;
    case 'select':
      return `select option ${x.index} in ${tdesc(x.t)}`;
    case 'press':
      return `press ${x.keys.join(' ')}`;
    case 'resize':
      return `resize ${x.width}px`;
    case 'theme':
      return `theme ${x.mode}`;
    case 'scroll':
      return `scroll ${x.y}`;
    case 'api':
      return x.rule ? `api rule ${x.rule.kind}${x.rule.status ? ` ${x.rule.status}` : ''} on /${x.rule.match}/` : 'api rules off';
    case 'wait':
      return `wait ${x.ms}ms`;
    default:
      return x.a;
  }
}
function tdesc(t: Target): string {
  return `<${t.tag}${t.role ? ` role=${t.role}` : ''}${t.type ? ` type=${t.type}` : ''}> "${t.name.slice(0, 50)}"${t.href ? ` href=${t.href.slice(0, 60)}` : ''}${t.nth ? ` #${t.nth}` : ''}`;
}

/** Things never clicked outside the dedicated danger phase: they end the run or wreck the seed. */
export const DANGER = /sign ?out|log ?out|delete (this )?repo|delete repository|transfer|archive (this )?repo|unarchive|change (repository )?visibility|make (this repository )?(public|private)|^rename$|i understand|leave (this )?org/i;

type Helpers = { __fuzzCands?: (f: 'click' | 'field') => Element[]; __fuzzName?: (el: Element) => string; __fuzzModal?: () => boolean };

/**
 * Candidate collection: targets for visible, enabled interactive elements (only inside the top
 * modal when one is open), via the in-page helpers of pagehelpers.ts.
 */
async function collect(page: Page, filter: 'click' | 'field'): Promise<Target[]> {
  return page
    .evaluate((filter) => {
      const w = window as unknown as Helpers;
      if (!w.__fuzzCands || !w.__fuzzName) return [];
      const cssPath = (el: Element): string => {
        const parts: string[] = [];
        let e: Element | null = el;
        while (e && e !== document.body && parts.length < 14) {
          const parent: Element | null = e.parentElement;
          if (!parent) break;
          parts.unshift(`${e.tagName.toLowerCase()}:nth-child(${Array.from(parent.children).indexOf(e) + 1})`);
          e = parent;
        }
        return `body > ${parts.join(' > ')}`;
      };
      const modal = w.__fuzzModal?.() ?? false;
      const counts = new Map<string, number>();
      const nameOf = w.__fuzzName;
      return w.__fuzzCands(filter).map((el) => {
        const tag = el.tagName.toLowerCase();
        const role = el.getAttribute('role') ?? '';
        const name = nameOf(el);
        const href = el.getAttribute('href') ?? '';
        const type = el.getAttribute('type') ?? '';
        const key = `${tag}|${role}|${name}|${href}|${type}`;
        const nth = counts.get(key) ?? 0;
        counts.set(key, nth + 1);
        const form = el.closest('form, [role=dialog], dialog');
        return {
          tag,
          role,
          name,
          href,
          type,
          nth,
          css: cssPath(el),
          inOverlay: modal || !!el.closest('[role=dialog],[role=menu],[role=listbox],[popover]'),
          scope: form ? cssPath(form) : '',
          header: !!el.closest('header, [role=banner]'),
        };
      });
    }, filter)
    .catch(() => []);
}

export async function clickables(page: Page): Promise<Target[]> {
  return collect(page, 'click');
}
export async function fields(page: Page): Promise<Target[]> {
  return collect(page, 'field');
}

/** Mark the element a target describes (data-fuzz-target) and return its selector, or null. */
async function resolve(page: Page, t: Target, filter: 'click' | 'field'): Promise<string | null> {
  const found = await page
    .evaluate(
      ([t, filter]) => {
        const w = window as unknown as Helpers;
        for (const el of Array.from(document.querySelectorAll('[data-fuzz-target]'))) el.removeAttribute('data-fuzz-target');
        if (!w.__fuzzCands || !w.__fuzzName) return false;
        const tt = t as Target;
        let n = 0;
        for (const el of w.__fuzzCands(filter)) {
          if (el.tagName.toLowerCase() !== tt.tag || (el.getAttribute('role') ?? '') !== tt.role || (el.getAttribute('href') ?? '') !== tt.href || (el.getAttribute('type') ?? '') !== tt.type) continue;
          if (w.__fuzzName(el) !== tt.name) continue;
          if (n++ === tt.nth) {
            el.setAttribute('data-fuzz-target', '1');
            return true;
          }
        }
        let fb: Element | null = null;
        try {
          fb = document.querySelector(tt.css);
        } catch {
          fb = null;
        }
        if (fb && fb.tagName.toLowerCase() === tt.tag) {
          fb.setAttribute('data-fuzz-target', '1');
          return true;
        }
        return false;
      },
      [t, filter] as const,
    )
    .catch(() => false);
  return found ? '[data-fuzz-target="1"]' : null;
}


/** Count of open overlays (menus, dialogs, listboxes, popovers). */
async function overlays(page: Page): Promise<{ n: number; what: string }> {
  return page
    .evaluate(() => {
      const els = Array.from(document.querySelectorAll('[role="dialog"], dialog[open], [role="menu"], [role="listbox"], [role="alertdialog"], [popover]')).filter((el) => {
        const b = el.getBoundingClientRect();
        if (b.width < 2 || b.height < 2) return false;
        if (el.hasAttribute('popover') && !el.matches(':popover-open')) return false;
        // Tooltips are popovers too; they follow focus and hover, not Escape-closable overlays.
        if (el.getAttribute('role') === 'tooltip' || /Tooltip/.test(String((el as HTMLElement).className))) return false;
        // A listbox that is part of the page (not floating) is not an overlay.
        if (el.getAttribute('role') === 'listbox' && !el.closest('[data-component="AnchoredOverlay"], [class*="Overlay"], [popover], [role=dialog]')) return false;
        return getComputedStyle(el).visibility !== 'hidden';
      });
      const d = els[els.length - 1];
      return { n: els.length, what: d ? `${d.tagName.toLowerCase()}[role=${d.getAttribute('role') ?? ''}] "${(d.getAttribute('aria-label') ?? (d as HTMLElement).innerText ?? '').trim().slice(0, 40)}"` : '' };
    })
    .catch(() => ({ n: 0, what: '' }));
}

/** Run one action. Unresolvable targets are skipped (returns false). */
export async function run(s: Session, x: Action): Promise<boolean> {
  const page = s.page;
  switch (x.a) {
    case 'goto':
      await s.goto(x.route);
      return true;
    case 'click':
    case 'check': {
      const sel = await resolve(page, x.t, 'click');
      if (!sel) return false;
      const loc = page.locator(sel).first();
      await loc.scrollIntoViewIfNeeded({ timeout: 1500 }).catch(() => {});
      try {
        await loc.click({ timeout: 2000, noWaitAfter: true });
      } catch (e) {
        const msg = String(e);
        const m = /<(\w+)[^>]*>[^\n]*intercepts pointer events/.exec(msg);
        if (m && !x.t.inOverlay) {
          const ov = await overlays(page);
          if (ov.n === 0) {
            const hit = await page
              .locator(sel)
              .first()
              .evaluate(async (el) => {
                // Still covered after the page had time to settle (not a transient layout shift)?
                await new Promise((r) => setTimeout(r, 500));
                const b = el.getBoundingClientRect();
                if (b.bottom < 0 || b.top > innerHeight) return '';
                const e = document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2);
                if (!e) return 'nothing';
                if (e === el || el.contains(e) || e.contains(el)) return '';
                const h = e as HTMLElement;
                const cls = typeof h.className === 'string' ? h.className.split(/\s+/).filter(Boolean).slice(0, 2).map((c) => c.replace(/^[A-Za-z0-9-]+_(?=[A-Za-z])/, '').replace(/^prc-(.*?)-[\w-]{5}$/, '$1')).join('.') : '';
                return `<${e.tagName.toLowerCase()}${cls ? `.${cls}` : ''}> "${(h.innerText ?? '').trim().slice(0, 30)}"`;
              })
              .catch(() => m[1] ?? '?');
            if (hit) s.add('covered-click', `covered by ${hit.replace(/"[^"]*"$/, '')}`, `${tdesc(x.t)} is covered by ${hit}`);
          }
        }
        return false;
      }
      return true;
    }
    case 'type': {
      const sel = await resolve(page, x.t, 'field');
      if (!sel) return false;
      const loc = page.locator(sel).first();
      const text = payload(x.p).text;
      try {
        if (x.append) {
          await loc.focus({ timeout: 1500 });
          await page.keyboard.insertText(text);
        } else await loc.fill(text, { timeout: 2500 });
        if (x.enter) await loc.press('Enter', { timeout: 1500, noWaitAfter: true });
      } catch {
        return false;
      }
      return true;
    }
    case 'select': {
      const sel = await resolve(page, x.t, 'click');
      if (!sel) return false;
      await page
        .locator(sel)
        .first()
        .evaluate((el, i) => {
          const s = el as HTMLSelectElement;
          if (s.options && s.options.length) {
            s.selectedIndex = i % s.options.length;
            s.dispatchEvent(new Event('change', { bubbles: true }));
          }
        }, x.index)
        .catch(() => {});
      return true;
    }
    case 'press':
      for (const k of x.keys) await page.keyboard.press(k).catch(() => {});
      return true;
    case 'escape': {
      const before = await overlays(page);
      await page.keyboard.press('Escape').catch(() => {});
      await page.waitForTimeout(250);
      if (before.n > 0) {
        const after = await overlays(page);
        if (after.n >= before.n) s.add('escape-overlay', `Escape left ${after.what.replace(/".*"$/, '')} open`, `Escape did not close the open overlay ${after.what} (${before.n} open before, ${after.n} after)`);
      }
      return true;
    }
    case 'back':
      await page.goBack({ waitUntil: 'domcontentloaded', timeout: 5000 }).catch(() => {});
      return true;
    case 'forward':
      await page.goForward({ waitUntil: 'domcontentloaded', timeout: 5000 }).catch(() => {});
      return true;
    case 'reload':
      await page.reload({ waitUntil: 'domcontentloaded' }).catch(() => {});
      return true;
    case 'resize':
      await s.resize(x.width);
      return true;
    case 'theme':
      await s.theme(x.mode);
      return true;
    case 'scroll':
      await page.mouse.wheel(0, x.y).catch(() => {});
      return true;
    case 'api':
      s.apiRules = x.rule ? [x.rule] : [];
      return true;
    case 'wait':
      await page.waitForTimeout(x.ms);
      return true;
  }
}

/** Keyboard shortcuts worth trying (legacy hotkeys included). */
export const KEYS: string[][] = [
  ['/'],
  ['Tab'],
  ['Shift+Tab'],
  ['Enter'],
  ['Space'],
  ['ArrowDown'],
  ['ArrowUp'],
  ['ArrowLeft'],
  ['ArrowRight'],
  ['Home'],
  ['End'],
  ['PageDown'],
  ['t'],
  ['w'],
  ['y'],
  ['l'],
  ['b'],
  ['c'],
  ['e'],
  ['?'],
  ['.'],
  ['g', 'i'],
  ['g', 'p'],
  ['g', 'c'],
  ['g', 'n'],
  ['g', 'd'],
  ['Control+k'],
  ['Control+Enter'],
  ['Meta+Enter'],
  ['Control+b'],
  ['Alt+ArrowUp'],
];
