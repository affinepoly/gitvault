/** Local equivalent of the legacy `test-id-props` package: `data-testid` outside production builds. */
export interface TestIdProps {
  /** Test ID to be queried by automated testing suites */
  'data-testid'?: string;
}

export const testIdProps = (value: string): TestIdProps => (import.meta.env.PROD ? {} : { 'data-testid': value });
