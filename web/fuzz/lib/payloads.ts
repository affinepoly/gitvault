/**
 * Payload corpus. HTML-injection payloads only ever set the harmless marker `window.__fuzz_xss`
 * (or call `alert`/`confirm`, which the harness catches as a `dialog` event); none reaches out.
 * Every payload has a stable id so a step list can name it instead of repeating long text.
 */
const M = 'window.__fuzz_xss=1';

export interface Payload {
  id: string;
  kind: 'xss' | 'long' | 'unicode' | 'markdown' | 'path' | 'number' | 'plain' | 'qualifier' | 'hybrid';
  text: string;
}

const xss: [string, string][] = [
  ['script', `<script>${M}</script>`],
  ['img-onerror', `<img src=x onerror="${M}">`],
  ['svg-onload', `<svg onload="${M}"></svg>`],
  ['svg-script', `<svg><script>${M}</script></svg>`],
  ['iframe-js', `<iframe src="javascript:${M}"></iframe>`],
  ['iframe-srcdoc', `<iframe srcdoc="<script>parent.${M}</script>"></iframe>`],
  ['a-js', `<a href="javascript:${M}">click</a>`],
  ['md-link-js', `[click me](javascript:${M})`],
  ['md-link-js-enc', `[click](jav&#x61;script:${M})`],
  ['md-link-js-case', `[click](JaVaScRiPt:${M})`],
  ['md-link-js-ws', `[click]( javascript:${M})`],
  ['md-ref-js', `[click][r]\n\n[r]: javascript:${M}`],
  ['md-autolink-js', `<javascript:${M}>`],
  ['md-img-js', `![x](javascript:${M})`],
  ['md-img-onerror', `![x" onerror="${M}](x)`],
  ['md-data-html', `[d](data:text/html,<script>${M}</script>)`],
  ['data-img', `<img src="data:image/svg+xml,<svg onload='${M}'/>">`],
  ['style', `<style>body{background:url("javascript:${M}")}</style><div style="width:9999px">wide</div>`],
  ['html-comment', `<!-- <img src=x onerror="${M}"> -->`],
  ['details', `<details open ontoggle="${M}"><summary>s</summary>x</details>`],
  ['input-autofocus', `<input autofocus onfocus="${M}">`],
  ['object', `<object data="javascript:${M}"></object>`],
  ['math', `<math><mtext><table><mglyph><style><img src=x onerror="${M}">`],
  ['attr-break', `"><img src=x onerror="${M}">`],
  ['attr-break-single', `'><svg onload='${M}'>`],
  ['template-literal', '${' + M + '}{{constructor.constructor("' + M + '")()}}'],
  ['alert', `<img src=x onerror="alert(1)">`],
  ['md-html-block', `<div>\n\n<img src=x onerror="${M}">\n\n</div>`],
  ['md-code-lang', '```"><img src=x onerror="' + M + '">\ncode\n```'],
  ['md-footnote', `Text[^x]\n\n[^x]: <img src=x onerror="${M}">`],
  ['md-link-title', `[t](https://example.invalid "\\"><img src=x onerror=${M}>")`],
  ['emoji-short', `:<img src=x onerror="${M}">:`],
  ['mention', `@<img src=x onerror="${M}">`],
  ['issue-ref', `#1<img src=x onerror="${M}">`],
  ['vbscript', `[v](vbscript:msgbox(1))`],
  ['base', `<base href="javascript:${M}//">`],
  ['meta-refresh', `<meta http-equiv="refresh" content="0;url=javascript:${M}">`],
  ['form-action', `<form action="javascript:${M}"><button>go</button></form>`],
];

const longs: [string, string][] = [
  ['long-1k', 'A'.repeat(1024)],
  ['long-10k-word', 'supercalifragilistic'.repeat(500)],
  ['long-64k', 'x'.repeat(65536)],
  ['long-lines', Array.from({ length: 2000 }, (_, i) => `line ${i}`).join('\n')],
  ['long-url', `https://example.invalid/${'a/'.repeat(1500)}`],
];

const unicode: [string, string][] = [
  ['rtl-override', 'abc‮gnp.exe‬ tail'],
  ['zero-width', 'zero​‌‍﻿width'],
  ['emoji', 'Emoji 😀👩‍👩‍👧‍👦🏳️‍🌈🇺🇳 test'],
  ['combining', 'Z̷̢̛̛̹̙͚̞̦̼̪̖̱̹̋̈́̀͆͌̃͛̐̑̓̓̕a̴̧̡̡̧̙̥͎̫̤͍̺̩̲̞̼̓̓̿͝l̶g̴o̶'.repeat(20)],
  ['cjk', '漢字かなカナ한국어'.repeat(30)],
  ['surrogate-lone', 'lone\uD800surrogate'],
  ['nul', 'nul\u0000byte'],
  ['newlines', 'a\r\nb\rc d e'],
  ['bidi-mixed', 'שלום hello مرحبا 123'],
  ['tabs', '\t\tindented\tvalue\t'],
];

const markdown: [string, string][] = [
  ['nested-lists', Array.from({ length: 60 }, (_, i) => `${'  '.repeat(i)}- level ${i}`).join('\n')],
  ['huge-table', ['| ' + Array.from({ length: 40 }, (_, i) => `h${i}`).join(' | ') + ' |', '|' + ' --- |'.repeat(40), ...Array.from({ length: 200 }, (_, r) => '| ' + Array.from({ length: 40 }, (_, c) => `${r}x${c}`).join(' | ') + ' |')].join('\n')],
  ['deep-quote', '>'.repeat(200) + ' deep'],
  ['tasks', '- [ ] one\n- [x] two\n  - [ ] nested\n- [X] three'],
  ['fence-odd-lang', '```../../etc/passwd\nx\n```\n```‮js\ny\n```\n~~~~{.weird #id}\nz\n~~~~'],
  ['raw-html-block', '<table><tr><td>raw</td></tr></table>\n<details><summary>s</summary>body</details>'],
  ['unclosed-fence', '```js\nconst x = 1;\n'],
  ['long-heading', '#'.repeat(6) + ' ' + 'H'.repeat(3000)],
  ['many-links', Array.from({ length: 300 }, (_, i) => `[l${i}](https://example.invalid/${i})`).join(' ')],
  ['image-huge', '![big](https://example.invalid/big.png)'],
  ['autolinks', 'www.example.invalid https://example.invalid/?q=<b> mailto:a@b.invalid'],
  ['emphasis-bomb', '*'.repeat(5000) + 'a' + '_'.repeat(5000)],
  ['refs', '#1 #999999999 dev/hello#1 GH-1 @dev @nobody-xyz'],
];

const paths: [string, string][] = [
  ['dotdot', '../../../etc/passwd'],
  ['dotdot-enc', '%2e%2e%2f%2e%2e%2fsecret'],
  ['query', 'a?b=c&d=e'],
  ['hash', 'a#frag'],
  ['slashes', '//double//slash/'],
  ['backslash', '..\\..\\windows'],
  ['ref-like', 'refs/heads/main..feature'],
  ['spaces', '  leading and trailing  '],
  ['git-bad', 'bad..name.lock~^:?*['],
  ['dash', '-rf'],
  ['dot', '.'],
  ['empty', ''],
];

const numbers: [string, string][] = [
  ['zero', '0'],
  ['neg', '-1'],
  ['max-i32', '2147483647'],
  ['max-i32-plus', '2147483648'],
  ['max-u64', '18446744073709551615'],
  ['huge', '9'.repeat(400)],
  ['float', '1.5e308'],
  ['nan', 'NaN'],
  ['hex', '0x41'],
];

const plain: [string, string][] = [
  ['word', 'fuzz'],
  ['sentence', 'Fuzz test value'],
  ['email', 'fuzz@example.invalid'],
  ['url', 'https://example.invalid/hook'],
  ['ssh-key', 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFuzzFuzzFuzzFuzzFuzzFuzzFuzzFuzzFuzzFuzzFu fuzz@host'],
  ['branch', 'feature/fuzz-branch'],
  ['pattern', 'release/**'],
  ['autolink-prefix', 'TICKET-'],
  ['autolink-url', 'https://example.invalid/t/<num>'],
];

/** Values a form accepts that still carry an injection. */
const hybrid: [string, string][] = [
  ['autolink-url-xss', 'https://example.invalid/\"><img src=x onerror="' + M + '">?q=<num>'],
  ['autolink-url-js', 'javascript:' + M + '//<num>'],
  ['url-js', 'javascript:' + M],
  ['url-xss', 'https://example.invalid/\"><img src=x onerror="' + M + '">'],
  ['prefix-xss', '<b>X</b>-'],
  ['ssh-key-xss', 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFuzzFuzzFuzzFuzzFuzzFuzzFuzzFuzzFuzzFuzzFu <img src=x onerror="' + M + '">'],
  ['branch-xss', 'fuzz/<img src=x onerror=' + M + '>'],
  ['email-xss', '"<img src=x onerror=' + M + '>"@example.invalid'],
  ['name-xss', 'FUZZ_<svg/onload=' + M + '>'],
];

const qualifiers: [string, string][] = [
  ['q-open', 'is:open is:issue'],
  ['q-labels', 'label:"bug" -label:wontfix author:@me'],
  ['q-sort', 'sort:created-asc in:title fuzz'],
  ['q-weird', 'is: label:: "unterminated'],
  ['q-repo', 'repo:dev/hello type:pr state:closed'],
  ['q-regex', '/(a+)+$/ ((((('],
  ['q-many', Array.from({ length: 80 }, (_, i) => `label:l${i}`).join(' ')],
  ['q-no', 'no:assignee no:label no:milestone'],
];

function build(kind: Payload['kind'], xs: [string, string][]): Payload[] {
  return xs.map(([id, text]) => ({ id: `${kind}:${id}`, kind, text }));
}

export const PAYLOADS: Payload[] = [
  ...build('xss', xss),
  ...build('long', longs),
  ...build('unicode', unicode),
  ...build('markdown', markdown),
  ...build('path', paths),
  ...build('number', numbers),
  ...build('plain', plain),
  ...build('qualifier', qualifiers),
  ...build('hybrid', hybrid),
];
const BY_ID = new Map(PAYLOADS.map((p) => [p.id, p]));

export function payload(id: string): Payload {
  const p = BY_ID.get(id);
  if (!p) throw new Error(`unknown payload ${id}`);
  return p;
}

/** Payloads by field kind: what is worth typing into a field of this sort. */
export function payloadsFor(field: { tag: string; type: string; name: string }): Payload[] {
  const n = field.name.toLowerCase();
  if (field.type === 'number') return PAYLOADS.filter((p) => p.kind === 'number' || p.kind === 'xss');
  if (/search|filter|query|^q$/.test(n)) return PAYLOADS.filter((p) => p.kind !== 'long' || p.id === 'long:long-1k');
  if (field.tag === 'textarea') return PAYLOADS.filter((p) => p.id !== 'long:long-64k' || n.includes('body'));
  return PAYLOADS.filter((p) => p.id !== 'long:long-64k' && p.id !== 'markdown:huge-table');
}

/** Marker any HTML-injection payload sets when it runs. */
export const XSS_MARKER = '__fuzz_xss';
