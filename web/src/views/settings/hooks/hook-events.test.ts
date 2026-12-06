import { describe, expect, test } from 'vitest';
import { HOOK_EVENTS, eventChoice, eventsFor, eventsSentence, hookBaseUrl, hookStatusClass, hookStatusMessage, pluralize, validateHookForm } from './hook-events';

describe('hook events', () => {
  test('display names follow the legacy registry', () => {
    const names = Object.fromEntries(HOOK_EVENTS.map((e) => [e.type, e.name]));
    expect(names.push).toBe('Pushes');
    expect(names.status).toBe('Statuses');
    expect(names.create).toBe('Branch or tag creation');
    expect(names.gollum).toBe('Wiki');
    expect(names.issues).toBe('Issues');
    expect(names.issue_dependencies).toBe('Issue dependencies');
    expect(names.security_and_analysis).toBe('Security and analyses');
    expect(names.watch).toBe('Watches');
  });

  test('sorted by display name', () => {
    const names = HOOK_EVENTS.map((e) => e.name);
    expect([...names].sort((a, b) => a.localeCompare(b))).toEqual(names);
  });

  test('pluralize', () => {
    expect(pluralize('branch protection rule')).toBe('branch protection rules');
    expect(pluralize('sub issues')).toBe('sub issues');
    expect(pluralize('registry package')).toBe('registry packages');
  });
});

describe('event selection', () => {
  test('choice from events', () => {
    expect(eventChoice(['push'])).toBe('push');
    expect(eventChoice(['*'])).toBe('all');
    expect(eventChoice(['push', '*'])).toBe('all');
    expect(eventChoice(['push', 'issues'])).toBe('custom');
    expect(eventChoice([])).toBe('custom');
  });

  test('events from choice', () => {
    expect(eventsFor('push', ['issues'])).toEqual(['push']);
    expect(eventsFor('all', ['issues'])).toEqual(['*']);
    expect(eventsFor('custom', ['*', 'issues', 'label'])).toEqual(['issues', 'label']);
  });

  test('events sentence', () => {
    expect(eventsSentence(['*'])).toBe('all events');
    expect(eventsSentence(['push'])).toBe('push');
    expect(eventsSentence(['push', 'issues'])).toBe('push and issues');
    expect(eventsSentence(['push', 'issues', 'label'])).toBe('push, issues, and label');
  });
});

describe('status', () => {
  test('class and message', () => {
    expect(hookStatusClass({ active: false })).toBe('inactive');
    expect(hookStatusMessage({ active: false })).toBe('This hook is inactive.');
    expect(hookStatusClass({ active: true, last_response: { code: null, status: 'unused', message: null } })).toBe('pending');
    expect(hookStatusMessage({ active: true })).toBe('This hook has never been triggered.');
    expect(hookStatusClass({ active: true, last_response: { code: 200, status: 'active', message: 'OK' } })).toBe('success');
    const failed = { active: true, last_response: { code: 500, status: 'misconfigured' as const, message: 'Invalid HTTP Response: 500' } };
    expect(hookStatusClass(failed)).toBe('failure');
    expect(hookStatusMessage(failed)).toBe('Last delivery was not successful. Invalid HTTP Response: 500.');
  });

  test('base url drops query and credentials', () => {
    expect(hookBaseUrl('https://user:pw@ci.example.com:8443/hook?token=x')).toBe('https://ci.example.com:8443/hook');
    expect(hookBaseUrl('example.com/x')).toBe('http://example.com/x');
  });
});

describe('form validation', () => {
  test('url and events', () => {
    expect(validateHookForm('', 'push', [])).toEqual({ url: "Payload URL can't be blank" });
    expect(validateHookForm('ftp://x', 'push', []).url).toBe('Payload URL must be an http(s) URL');
    expect(validateHookForm('not a url', 'push', []).url).toBe('Payload URL is not a valid URL');
    expect(validateHookForm('https://x.test/h', 'custom', []).events).toBe('Select at least one event');
    expect(validateHookForm('https://x.test/h', 'custom', ['issues'])).toEqual({});
  });
});
