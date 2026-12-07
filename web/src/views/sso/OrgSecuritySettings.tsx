/**
 * `/organizations/:org/settings/security` (orgs/security_settings/index.html.erb), reduced to the
 * "SAML single sign-on" section this server serves: enable SAML, the identity provider's sign-on
 * URL, issuer and certificate, the signature and digest methods, the single sign-on and assertion
 * consumer service URLs to give the identity provider, and "Require SAML SSO authentication".
 * Saving the first time shows the organization's recovery codes once; they can be regenerated.
 * Disabling asks to type the organization name (legacy confirmation). Every change needs sudo
 * mode. Owners only (others get the server's 404). Dropped: "Test SAML configuration", team
 * synchronization, two-factor requirements and the member removal preview (not served).
 */
import { LinkIcon, PencilIcon, ShieldLockIcon } from '@primer/octicons-react';
import { Button, Checkbox, Dialog, Flash, FormControl, Link as PrimerLink, NavList, Select, Spinner, Textarea, TextInput } from '@primer/react';
import { useCallback, useEffect, useState } from 'react';
import { Link, Navigate, useLocation, useParams } from 'react-router-dom';

import { SignInError } from '../../api/signin';
import { DIGEST_METHODS, SIGNATURE_METHODS, sso, ssoPagePath, type SamlProviderFields, type SamlProviderSettings } from '../../api/sso';
import { useApi } from '../../app/ApiContext';
import { loginPath } from '../../app/navigation';
import { BorderBox, BoxRow, Note, Subhead } from '../settings/components';
import layout from '../settings/SettingsLayout.module.css';
import { useSudo } from '../user-settings/Sudo';
import headerStyles from '../user-settings/UserSettings.module.css';
import { OwnerAvatar } from './SsoPrompt';
import styles from './Sso.module.css';

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const DEFAULT_SIGNATURE = SIGNATURE_METHODS[1]![1];
const DEFAULT_DIGEST = DIGEST_METHODS[1]![1];
const labelOf = (list: [string, string][], uri: string) => list.find(([, u]) => u === uri)?.[0] ?? uri;

function blank(): SamlProviderFields {
  return { sso_url: '', issuer: '', idp_certificate: '', signature_method: DEFAULT_SIGNATURE, digest_method: DEFAULT_DIGEST, enforced: false };
}

function fieldsOf(s: SamlProviderSettings): SamlProviderFields {
  const p = s.provider;
  if (!p) return blank();
  return {
    sso_url: p.sso_url,
    issuer: p.issuer ?? '',
    idp_certificate: p.idp_certificate,
    signature_method: p.signature_method,
    digest_method: p.digest_method,
    enforced: p.enforced,
  };
}

function RecoveryCodeList({ org, codes }: { org: string; codes: string[] }) {
  const download = () => {
    const url = URL.createObjectURL(new Blob([codes.join('\n') + '\n'], { type: 'text/plain' }));
    const a = document.createElement('a');
    a.href = url;
    a.download = `${org}-saml-recovery-codes.txt`;
    a.click();
    URL.revokeObjectURL(url);
  };
  return (
    <BoxRow>
      <Flash variant="warning" className="mb-3">
        Save your recovery codes in a safe place. They are shown only once. If your IdP is unavailable you can use a recovery code to skip single sign-on and access the{' '}
        {org} organization.
      </Flash>
      <ul className={styles.Codes} aria-label="Recovery codes">
        {codes.map((c) => (
          <li key={c}>{c}</li>
        ))}
      </ul>
      <div className="d-flex gap-2 mt-3">
        <Button size="small" onClick={download}>
          Download
        </Button>
        <Button size="small" onClick={() => void navigator.clipboard?.writeText(codes.join('\n'))}>
          Copy
        </Button>
      </div>
    </BoxRow>
  );
}

function DisableDialog({ org, busy, onConfirm, onClose }: { org: string; busy: boolean; onConfirm: () => void; onClose: () => void }) {
  const [typed, setTyped] = useState('');
  return (
    <Dialog
      title="Are you sure you want to disable SAML?"
      onClose={onClose}
      width="medium"
      renderFooter={() => (
        <Dialog.Footer>
          <Button variant="danger" block disabled={busy || typed !== org} onClick={onConfirm}>
            I understand, disable SAML authentication
          </Button>
        </Dialog.Footer>
      )}
    >
      <p>
        Disabling SAML authentication for the <strong>{org}</strong> organization will trigger the following changes:
      </p>
      <ul className="pl-4 mb-3">
        <li>SSO authorizations for all credentials will be removed and must be re-authorized after SAML is re-configured</li>
        <li>The SAML identity provider configuration will be removed and must be re-entered to re-enable SSO</li>
      </ul>
      <FormControl>
        <FormControl.Label>
          To confirm, type the organization name <strong>{org}</strong>
        </FormControl.Label>
        <TextInput block autoComplete="off" value={typed} onChange={(e) => setTyped(e.target.value)} />
      </FormControl>
    </Dialog>
  );
}

export function OrgSecuritySettings() {
  const { org = '' } = useParams();
  const { api } = useApi();
  const { pathname } = useLocation();
  const { run, dialog } = useSudo();
  const [settings, setSettings] = useState<SamlProviderSettings | null>(null);
  const [fields, setFields] = useState<SamlProviderFields>(blank);
  const [enabled, setEnabled] = useState(false);
  const [editMethods, setEditMethods] = useState(false);
  const [codes, setCodes] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmDisable, setConfirmDisable] = useState(false);
  const [signedOut, setSignedOut] = useState(false);

  const load = useCallback(() => {
    sso.samlSettings(api, org).then(
      (s) => {
        setSettings(s);
        setFields(fieldsOf(s));
        setEnabled(Boolean(s.provider));
      },
      (e: unknown) => {
        if (e instanceof SignInError && e.signInRequired) setSignedOut(true);
        else setError(errText(e));
      },
    );
  }, [api, org]);
  useEffect(load, [load]);
  useEffect(() => {
    document.title = `Authentication security · ${org} · GitVault`;
  }, [org]);

  if (signedOut) return <Navigate to={loginPath(pathname)} replace />;

  const act = async <T,>(what: () => Promise<T>, then: (r: T) => void) => {
    setBusy(true);
    setError(null);
    setSaved(null);
    try {
      const r = await run(what);
      if (r !== undefined) then(r);
    } catch (e) {
      setError(e instanceof SignInError && e.errors.length ? e.errors.join('\n') : errText(e));
    }
    setBusy(false);
  };

  const save = () =>
    act(
      () => sso.saveSaml(api, org, fields),
      (r) => {
        setSettings(r);
        setFields(fieldsOf(r));
        if (r.recovery_codes) setCodes(r.recovery_codes);
        setSaved('SAML single sign-on settings saved.');
      },
    );

  const disable = () =>
    act(
      () => sso.deleteSaml(api, org),
      () => {
        setConfirmDisable(false);
        setCodes(null);
        setEnabled(false);
        load();
      },
    );

  const set = <K extends keyof SamlProviderFields>(k: K, v: SamlProviderFields[K]) => setFields((f) => ({ ...f, [k]: v }));
  const savedProvider = settings?.provider ?? null;
  const ssoUrl = ssoPagePath('orgs', org);

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 mt-4">
      {dialog}
      {confirmDisable ? <DisableDialog org={org} busy={busy} onConfirm={() => void disable()} onClose={() => setConfirmDisable(false)} /> : null}
      <div className={headerStyles.header}>
        <OwnerAvatar kind="orgs" name={org} />
        <div>
          <h1 className={headerStyles.title}>{org}</h1>
          <p className={headerStyles.sub}>Organization account</p>
        </div>
      </div>
      <div className={layout.layout}>
        <div className={layout.sidebar}>
          <NavList aria-label="Organization settings">
            <NavList.Group title="Security">
              <NavList.Item as={Link} to={pathname} aria-current="page">
                <NavList.LeadingVisual>
                  <ShieldLockIcon />
                </NavList.LeadingVisual>
                Authentication security
              </NavList.Item>
            </NavList.Group>
          </NavList>
        </div>
        <div className={layout.main}>
          <Subhead
            id="saml-settings"
            description={
              <>
                Manage your organization’s membership while adding another level of security with SAML.
              </>
            }
          >
            SAML single sign-on
          </Subhead>
          {error ? (
            <Flash variant="danger" className="mb-3" role="alert">
              {error.split('\n').map((l, i) => (
                <div key={i}>{l}</div>
              ))}
            </Flash>
          ) : null}
          {saved ? (
            <Flash variant="success" className="mb-3">
              {saved}
            </Flash>
          ) : null}
          {settings === null ? (
            error ? null : (
              <Spinner size="medium" />
            )
          ) : (
            <form
              onSubmit={(ev) => {
                ev.preventDefault();
                void save();
              }}
            >
              <FormControl>
                <Checkbox
                  checked={enabled}
                  onChange={(e) => {
                    if (!e.target.checked && savedProvider) setConfirmDisable(true);
                    else setEnabled(e.target.checked);
                  }}
                />
                <FormControl.Label>Enable SAML authentication</FormControl.Label>
                <FormControl.Caption>
                  Enable SAML authentication for your organization through an identity provider like Azure, Okta, OneLogin, Ping Identity or your custom SAML 2.0
                  provider.
                </FormControl.Caption>
              </FormControl>

              {enabled ? (
                <>
                  {savedProvider ? (
                    <BorderBox className="my-4">
                      {codes ? <RecoveryCodeList org={org} codes={codes} /> : null}
                      <BoxRow>
                        <div className="d-flex flex-items-center gap-3">
                          <p className={`${styles.Info} flex-auto`}>
                            <ShieldLockIcon className={styles.InfoIcon} />
                            <span>
                              {settings.recovery_codes_remaining} unused recovery codes. If your IdP is unavailable you can use a recovery code to skip single sign-on
                              and access the {org} organization.
                            </span>
                          </p>
                          <Button size="small" disabled={busy} onClick={() => void act(() => sso.regenerateCodes(api, org), (r) => {
                            setCodes(r.recovery_codes);
                            setSettings({ ...settings, recovery_codes_remaining: r.recovery_codes_remaining });
                          })}>
                            Generate new recovery codes
                          </Button>
                        </div>
                      </BoxRow>
                      <BoxRow>
                        <p className={styles.Info}>
                          <LinkIcon className={styles.InfoIcon} />
                          <span>
                            The {org} organization single sign-on URL is{' '}
                            <PrimerLink as={Link} to={ssoUrl} inline>
                              {`${location.origin}${ssoUrl}`}
                            </PrimerLink>
                            .
                          </span>
                        </p>
                      </BoxRow>
                    </BorderBox>
                  ) : null}

                  <FormControl className="mt-3">
                    <FormControl.Label>Sign on URL</FormControl.Label>
                    <TextInput
                      type="url"
                      block
                      autoComplete="off"
                      placeholder="https://yourapp.example.com/apps/appId"
                      value={fields.sso_url}
                      onChange={(e) => set('sso_url', e.target.value)}
                    />
                    <FormControl.Caption>Members will be forwarded here when signing in to your organization</FormControl.Caption>
                  </FormControl>
                  <FormControl className="mt-3">
                    <FormControl.Label>Issuer</FormControl.Label>
                    <TextInput type="url" block autoComplete="off" placeholder="https://example.com" value={fields.issuer} onChange={(e) => set('issuer', e.target.value)} />
                    <FormControl.Caption>Typically a unique URL generated by your SAML identity provider</FormControl.Caption>
                  </FormControl>
                  <FormControl className="mt-3">
                    <FormControl.Label>Public certificate</FormControl.Label>
                    <Textarea
                      block
                      rows={12}
                      className={styles.Certificate}
                      placeholder="Paste your x509 certificate here"
                      value={fields.idp_certificate}
                      onChange={(e) => set('idp_certificate', e.target.value)}
                    />
                  </FormControl>
                  <div className={styles.Methods}>
                    {editMethods ? (
                      <>
                        <span>Your SAML provider is using the</span>
                        <Select size="small" aria-label="Signature Method" value={fields.signature_method} onChange={(e) => set('signature_method', e.target.value)}>
                          {SIGNATURE_METHODS.map(([l, u]) => (
                            <Select.Option key={u} value={u}>
                              {l}
                            </Select.Option>
                          ))}
                        </Select>
                        <span>Signature Method and the</span>
                        <Select size="small" aria-label="Digest Method" value={fields.digest_method} onChange={(e) => set('digest_method', e.target.value)}>
                          {DIGEST_METHODS.map(([l, u]) => (
                            <Select.Option key={u} value={u}>
                              {l}
                            </Select.Option>
                          ))}
                        </Select>
                        <span>Digest Method.</span>
                      </>
                    ) : (
                      <>
                        <span>
                          Your SAML provider is using the <strong>{labelOf(SIGNATURE_METHODS, fields.signature_method)}</strong> Signature Method and the{' '}
                          <strong>{labelOf(DIGEST_METHODS, fields.digest_method)}</strong> Digest Method.
                        </span>
                        <Button size="small" variant="invisible" aria-label="Modify Signature and Digest Methods" onClick={() => setEditMethods(true)}>
                          <PencilIcon />
                        </Button>
                      </>
                    )}
                  </div>
                  <Note>
                    The assertion consumer service URL is <code>{settings.service_provider.acs_url}</code>. The service provider entity ID is{' '}
                    <code>{settings.service_provider.entity_id}</code>, and its metadata is at{' '}
                    {savedProvider ? (
                      <PrimerLink href={settings.service_provider.metadata_url} inline>
                        {settings.service_provider.metadata_url}
                      </PrimerLink>
                    ) : (
                      <code>{settings.service_provider.metadata_url}</code>
                    )}
                    .
                  </Note>

                  <FormControl className="mt-4">
                    <Checkbox checked={fields.enforced} onChange={(e) => set('enforced', e.target.checked)} />
                    <FormControl.Label>Require SAML SSO authentication for all members of the {org} organization.</FormControl.Label>
                    <FormControl.Caption>
                      Members will have to sign in with your identity provider before they can access the organization’s resources.
                    </FormControl.Caption>
                  </FormControl>

                  <div className="d-flex gap-2 mt-4">
                    <Button type="submit" variant="primary" disabled={busy || !fields.sso_url.trim() || !fields.idp_certificate.trim()}>
                      Save
                    </Button>
                  </div>
                </>
              ) : null}
            </form>
          )}
        </div>
      </div>
    </div>
  );
}
