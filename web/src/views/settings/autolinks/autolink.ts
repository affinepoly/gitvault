/**
 * Autolink reference logic, from packages/repositories/app/models/key_link.rb in /work/decoded:
 * the example key and URL shown in the list and the form preview (`example_key`, `example_url`,
 * `url` replaces the first `<num>`), and the model validations, run in the browser so the form
 * can show them before submitting.
 */
export const URL_NUMBER_TEMPLATE = '<num>';

export interface AutolinkInput {
  key_prefix: string;
  url_template: string;
  is_alphanumeric: boolean;
}

export const exampleNumber = (alphanumeric: boolean) => (alphanumeric ? '1a23v' : '123');
export const exampleKey = (l: Pick<AutolinkInput, 'key_prefix' | 'is_alphanumeric'>) => `${l.key_prefix}${exampleNumber(l.is_alphanumeric)}`;
/** `KeyLink#url`: Ruby `String#sub` replaces only the first token. */
export const autolinkUrl = (template: string, num: string) => template.replace(URL_NUMBER_TEMPLATE, num);
export const exampleUrl = (l: Pick<AutolinkInput, 'url_template' | 'is_alphanumeric'>) => autolinkUrl(l.url_template, exampleNumber(l.is_alphanumeric));

const KEY_PREFIX_RE = /^[a-z]([a-z0-9.\-_+=:/#]{0,30}[a-z.\-_+=:/#])?$/i;

export interface AutolinkErrors {
  key_prefix?: string;
  url_template?: string;
  base?: string;
}

/** KeyLink validations; `existing` are the repository's current prefixes. */
export function validateAutolink(l: AutolinkInput, existing: string[] = []): AutolinkErrors {
  const e: AutolinkErrors = {};
  const p = l.key_prefix;
  if (!p) e.key_prefix = "Reference prefix can't be blank";
  else if (p.length > 32) e.key_prefix = 'Reference prefix is too long (maximum is 32 characters)';
  else if (!/^[a-z]/i.test(p)) e.key_prefix = 'Reference prefix must begin with a letter';
  else if (/[0-9]$/.test(p)) e.key_prefix = 'Reference prefix must not end with a number';
  else if (!KEY_PREFIX_RE.test(p)) e.key_prefix = 'Reference prefix must only contain letters, numbers, or .-_+=:/#';
  else if (existing.some((x) => x.toLowerCase() === p.toLowerCase())) e.key_prefix = 'Reference prefix has already been taken';
  else {
    const lower = p.toLowerCase();
    for (const x of existing) {
      const xl = x.toLowerCase();
      if (xl.startsWith(lower)) {
        e.base = `The existing prefix "${x}" starts with the new prefix, which could cause overlap. Please choose a different prefix.`;
        break;
      }
      if (lower.startsWith(xl)) {
        e.base = `The new prefix starts with the existing prefix "${x}", which could cause overlap. Please choose a different prefix.`;
        break;
      }
    }
  }
  const u = l.url_template;
  if (!u) e.url_template = "Target URL can't be blank";
  else if (/\s/.test(u)) e.url_template = 'Target URL must not contain white space';
  else if (/["']/.test(u)) e.url_template = 'Target URL must not contain quotes';
  else {
    let scheme = '';
    try {
      scheme = new URL(u).protocol;
    } catch {
      e.url_template = 'Target URL must be an absolute URL';
    }
    if (!e.url_template && scheme !== 'http:' && scheme !== 'https:') e.url_template = 'Target URL must be an http(s) URL';
    else if (!e.url_template && !u.includes(URL_NUMBER_TEMPLATE)) e.url_template = `Target URL is missing a ${URL_NUMBER_TEMPLATE} token`;
  }
  return e;
}

/** True when the preview can be shown (legacy shows it once the key link is valid). */
export const previewable = (l: AutolinkInput, existing: string[] = []) => Object.keys(validateAutolink(l, existing)).length === 0;
