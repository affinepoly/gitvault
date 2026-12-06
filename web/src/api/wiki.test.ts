import { describe, expect, test } from 'vitest';
import {
  AnchorSlugger,
  bareName,
  cname,
  isFooter,
  isSidebar,
  isSpecialPage,
  nameMatches,
  rewriteWikiLinks,
  sortPages,
  titleFromSlug,
  toParam,
  tocFromMarkdown,
  wikiCloneUrl,
} from './wiki';

describe('Gollum names', () => {
  test('cname and toParam', () => {
    expect(cname('Getting started')).toBe('Getting-started');
    expect(cname('a/b<c>d+e f', '_')).toBe('a_b_c_d_e_f');
    expect(toParam('docs/Getting started.md')).toBe('Getting-started');
    expect(toParam('Home')).toBe('Home');
  });
  test('bareName keeps leading-dot and trailing-dot names', () => {
    expect(bareName('Home.md')).toBe('Home');
    expect(bareName('dir/Release-notes.markdown')).toBe('Release-notes');
    expect(bareName('.hidden')).toBe('.hidden');
    expect(bareName('name.')).toBe('name.');
    expect(bareName('v1.2-notes')).toBe('v1');
  });
  test('titleFromSlug reads - as space and U+2010 as a hyphen', () => {
    expect(titleFromSlug('Getting-started')).toBe('Getting started');
    expect(titleFromSlug('Self‐hosted-runners.md')).toBe('Self-hosted runners');
  });
  test('sidebar, footer and special pages', () => {
    expect(isSidebar('_Sidebar.md')).toBe(true);
    expect(isSidebar('docs/_sidebar.rest')).toBe(true);
    expect(isFooter('_Footer.md')).toBe(true);
    expect(isFooter('Footer.md')).toBe(false);
    expect(isSpecialPage('_Sidebar.md')).toBe(true);
    expect(isSpecialPage('Home.md')).toBe(false);
  });
  test('nameMatches compares the cname of both names, case-insensitively', () => {
    expect(nameMatches('Getting started', 'Getting-started.md')).toBe(true);
    expect(nameMatches('getting started', 'Getting started.md')).toBe(true);
    expect(nameMatches('Getting started', 'Getting_started.md')).toBe(false);
    expect(nameMatches('Other', 'Getting-started.md')).toBe(false);
  });
  test('sortPages puts Home first and hides special pages', () => {
    const p = (title: string, path = `${title}.md`) => ({ title, path });
    expect(sortPages([p('zeta'), p('_Sidebar'), p('Alpha'), p('Home'), p('beta')]).map((x) => x.title)).toEqual(['Home', 'Alpha', 'beta', 'zeta']);
  });
  test('wikiCloneUrl', () => {
    expect(wikiCloneUrl('http://h/dev/hello.git')).toBe('http://h/dev/hello.wiki.git');
    expect(wikiCloneUrl('http://h/dev/hello')).toBe('http://h/dev/hello.wiki.git');
  });
});

describe('rewriteWikiLinks', () => {
  const href = (slug: string, anchor: string) => `#/o/r/wiki/${slug}${anchor ? `?h=${anchor}` : ''}`;
  test('plain, labelled and anchored links', () => {
    expect(rewriteWikiLinks('See [[Getting started]].', href)).toBe('See [Getting started](<#/o/r/wiki/Getting-started>).');
    expect(rewriteWikiLinks('[[the API|API Reference]]', href)).toBe('[the API](<#/o/r/wiki/API-Reference>)');
    expect(rewriteWikiLinks('[[Home#install]]', href)).toBe('[Home#install](<#/o/r/wiki/Home?h=install>)');
  });
  test('marks missing pages absent', () => {
    expect(rewriteWikiLinks('[[Nope]]', href, () => false)).toBe('[Nope](<#/o/r/wiki/Nope> "absent")');
  });
  test('images and external targets', () => {
    expect(rewriteWikiLinks('[[logo.png]]', href)).toBe('![](logo.png)');
    expect(rewriteWikiLinks('[[Site|https://example.com]]', href)).toBe('[Site](https://example.com)');
  });
  test('leaves code alone', () => {
    const md = 'Use `[[Page]]` here\n```\n[[Page]]\n```\n[[Page]]';
    expect(rewriteWikiLinks(md, href)).toBe('Use `[[Page]]` here\n```\n[[Page]]\n```\n[Page](<#/o/r/wiki/Page>)');
  });
  test('escapes brackets in link text', () => {
    expect(rewriteWikiLinks('[[a]b|Page]]', href)).toBe('[[a]b|Page]]');
  });
});

describe('table of contents', () => {
  test('levels relative to the top heading, unique anchors, code skipped', () => {
    const md = '## Install\ntext\n### From `source`\n```\n# not a heading\n```\n## Install\n## [Usage](x) ##';
    expect(tocFromMarkdown(md)).toEqual([
      { level: 0, text: 'Install', anchor: 'install' },
      { level: 1, text: 'From source', anchor: 'from-source' },
      { level: 0, text: 'Install', anchor: 'install-1' },
      { level: 0, text: 'Usage', anchor: 'usage' },
    ]);
  });
  test('empty without headings', () => {
    expect(tocFromMarkdown('just text')).toEqual([]);
  });
  test('slugger drops punctuation', () => {
    const s = new AnchorSlugger();
    expect(s.slug("What's new?")).toBe('whats-new');
    expect(s.slug("What's new?")).toBe('whats-new-1');
  });
});
