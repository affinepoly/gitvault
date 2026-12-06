/**
 * Dev fixtures for the Actions endpoints: workflows, runs, jobs with steps, job logs (ANSI colours,
 * groups, errors), artifacts and annotations. Times are relative to load time so "Today at" and
 * durations look current. No tokens or secrets.
 */
import type { Annotation, Artifact, Job, JobStep, RunConclusion, RunStatus, Workflow, WorkflowRun } from '../../actions';

const NOW = Date.now();
const iso = (msAgo: number) => new Date(NOW - msAgo).toISOString().replace(/\.\d{3}Z$/, 'Z');
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

const API = 'http://127.0.0.1:8080/repos/{owner}/{repo}';
const WEB = 'http://127.0.0.1:8080/{owner}/{repo}';

const users = {
  affinepoly: { login: 'affinepoly', id: 213515819, type: 'User' },
  alice: { login: 'alice-chen', id: 1001, type: 'User' },
  dana: { login: 'dana-ramos', id: 1002, type: 'User' },
  bot: { login: 'dependabot[bot]', id: 49699333, type: 'Bot' },
};

export const WORKFLOWS: Workflow[] = [
  { name: 'CI', path: '.gitvault/workflows/ci.yml', state: 'active' },
  { name: 'CodeQL', path: '.gitvault/workflows/codeql.yml', state: 'active' },
  { name: 'Release', path: '.gitvault/workflows/release.yml', state: 'active' },
  { name: 'Deploy docs', path: '.gitvault/workflows/docs.yml', state: 'active' },
  { name: 'Nightly fuzzing', path: '.gitvault/workflows/fuzz.yml', state: 'disabled_manually' },
].map((w, i) => ({
  id: 7000 + i,
  node_id: `W_${7000 + i}`,
  ...w,
  created_at: iso(200 * DAY),
  updated_at: iso(3 * DAY),
  url: `${API}/actions/workflows/${7000 + i}`,
  html_url: `${WEB}/blob/main/${w.path}`,
  badge_url: `${WEB}/workflows/${encodeURIComponent(w.name)}/badge.svg`,
}));

interface RunSeed {
  wf: number;
  title: string;
  event: string;
  branch: string;
  status: RunStatus;
  conclusion: RunConclusion | null;
  ago: number;
  minutes: number;
  actor: keyof typeof users;
  pr?: number;
}

const SEEDS: RunSeed[] = [
  { wf: 0, title: 'web: port the Actions tab from the legacy frontend', event: 'pull_request', branch: 'actions-tab', status: 'in_progress', conclusion: null, ago: 4 * MIN, minutes: 4, actor: 'affinepoly', pr: 128 },
  { wf: 1, title: 'CodeQL', event: 'schedule', branch: 'main', status: 'queued', conclusion: null, ago: 2 * MIN, minutes: 0, actor: 'affinepoly' },
  { wf: 0, title: 'api: mount the actions routes in gitvault-server', event: 'push', branch: 'main', status: 'completed', conclusion: 'failure', ago: 50 * MIN, minutes: 7, actor: 'alice' },
  { wf: 0, title: 'Bump serde from 1.0.210 to 1.0.215', event: 'pull_request', branch: 'dependabot/cargo/serde-1.0.215', status: 'completed', conclusion: 'success', ago: 3 * HOUR, minutes: 6, actor: 'bot', pr: 127 },
  { wf: 3, title: 'docs: describe the runner registration flow', event: 'push', branch: 'main', status: 'completed', conclusion: 'success', ago: 5 * HOUR, minutes: 2, actor: 'dana' },
  { wf: 2, title: 'v0.5.0', event: 'release', branch: 'v0.5.0', status: 'completed', conclusion: 'success', ago: 1 * DAY, minutes: 18, actor: 'affinepoly' },
  { wf: 0, title: 'store: retry MySQL deadlocks once', event: 'pull_request', branch: 'mysql-retry', status: 'completed', conclusion: 'cancelled', ago: 1 * DAY + 2 * HOUR, minutes: 3, actor: 'alice', pr: 125 },
  { wf: 1, title: 'CodeQL', event: 'schedule', branch: 'main', status: 'completed', conclusion: 'success', ago: 1 * DAY + 4 * HOUR, minutes: 11, actor: 'affinepoly' },
  { wf: 0, title: 'checks: annotations pagination', event: 'push', branch: 'main', status: 'completed', conclusion: 'success', ago: 2 * DAY, minutes: 6, actor: 'dana' },
  { wf: 0, title: 'Revert "checks: annotations pagination"', event: 'workflow_dispatch', branch: 'main', status: 'completed', conclusion: 'skipped', ago: 2 * DAY + HOUR, minutes: 0, actor: 'affinepoly' },
  { wf: 2, title: 'v0.5.0-rc.1', event: 'release', branch: 'v0.5.0-rc.1', status: 'completed', conclusion: 'timed_out', ago: 3 * DAY, minutes: 60, actor: 'affinepoly' },
  { wf: 3, title: 'docs: fix links to the API reference', event: 'push', branch: 'main', status: 'completed', conclusion: 'success', ago: 4 * DAY, minutes: 2, actor: 'dana' },
  { wf: 0, title: 'web: notifications inbox', event: 'pull_request', branch: 'notifications', status: 'waiting', conclusion: null, ago: 4 * DAY + HOUR, minutes: 0, actor: 'alice', pr: 120 },
  { wf: 0, title: 'auth: hash tokens with argon2id', event: 'push', branch: 'main', status: 'completed', conclusion: 'success', ago: 6 * DAY, minutes: 5, actor: 'affinepoly' },
  { wf: 4, title: 'Nightly fuzzing', event: 'schedule', branch: 'main', status: 'completed', conclusion: 'failure', ago: 20 * DAY, minutes: 45, actor: 'affinepoly' },
  { wf: 0, title: 'repos: rename detection', event: 'push', branch: 'main', status: 'completed', conclusion: 'success', ago: 400 * DAY, minutes: 4, actor: 'dana' },
];

const runNumbers = new Map<number, number>();

export const RUNS: WorkflowRun[] = SEEDS.slice()
  .reverse()
  .map((s, i) => {
    const wf = WORKFLOWS[s.wf] as Workflow;
    const n = (runNumbers.get(wf.id) ?? 0) + 1;
    runNumbers.set(wf.id, n);
    const id = 9_100_000 + i;
    const sha = (0x1f3a9c0 + i * 7919).toString(16).padStart(7, '0') + 'e2b4c6d8a0f1e3b5c7d9a1b3c5d7e9f1a3b';
    return {
      id,
      name: wf.name,
      node_id: `WFR_${id}`,
      head_branch: s.branch,
      head_sha: sha.slice(0, 40),
      path: wf.path,
      display_title: s.title,
      run_number: n,
      event: s.event,
      status: s.status,
      conclusion: s.conclusion,
      workflow_id: wf.id,
      check_suite_id: 50_000 + i,
      url: `${API}/actions/runs/${id}`,
      html_url: `${WEB}/actions/runs/${id}`,
      pull_requests: s.pr ? [{ number: s.pr, head: { ref: s.branch }, base: { ref: 'main' } }] : [],
      created_at: iso(s.ago),
      updated_at: iso(Math.max(0, s.ago - s.minutes * MIN)),
      actor: users[s.actor],
      triggering_actor: users[s.actor],
      run_attempt: 1,
      run_started_at: iso(s.ago),
      jobs_url: `${API}/actions/runs/${id}/jobs`,
      logs_url: `${API}/actions/runs/${id}/logs`,
      artifacts_url: `${API}/actions/runs/${id}/artifacts`,
      cancel_url: `${API}/actions/runs/${id}/cancel`,
      rerun_url: `${API}/actions/runs/${id}/rerun`,
      previous_attempt_url: null,
      workflow_url: wf.url,
      head_commit: { id: sha.slice(0, 40), message: s.title, timestamp: iso(s.ago), author: { name: users[s.actor].login } },
    };
  })
  .reverse();

const STEP_NAMES: Record<string, string[]> = {
  build: ['Set up job', 'Checkout', 'Install Rust toolchain', 'Cache cargo registry', 'cargo build', 'Post Checkout', 'Complete job'],
  test: ['Set up job', 'Checkout', 'Install Rust toolchain', 'cargo test --workspace', 'Upload test results', 'Post Checkout', 'Complete job'],
  lint: ['Set up job', 'Checkout', 'cargo clippy', 'npm run lint', 'Complete job'],
  web: ['Set up job', 'Checkout', 'Set up Node', 'npm ci', 'npm run build', 'npm test', 'Upload dist', 'Complete job'],
  analyze: ['Set up job', 'Checkout', 'Initialize CodeQL', 'Autobuild', 'Perform CodeQL Analysis', 'Complete job'],
  publish: ['Set up job', 'Checkout', 'Build release binaries', 'Publish release assets', 'Complete job'],
  docs: ['Set up job', 'Checkout', 'Build docs', 'Deploy to pages', 'Complete job'],
};

interface JobSeed {
  name: string;
  steps: keyof typeof STEP_NAMES;
  needs: number[];
  /** Index of the failing step, if the run failed in this job. */
  failAt?: number;
}

const JOBS_BY_WORKFLOW: JobSeed[][] = [
  [
    { name: 'lint', steps: 'lint', needs: [] },
    { name: 'build (ubuntu-latest)', steps: 'build', needs: [] },
    { name: 'build (macos-latest)', steps: 'build', needs: [] },
    { name: 'test', steps: 'test', needs: [1, 2], failAt: 3 },
    { name: 'web', steps: 'web', needs: [0] },
  ],
  [{ name: 'Analyze (rust)', steps: 'analyze', needs: [] }, { name: 'Analyze (javascript)', steps: 'analyze', needs: [] }],
  [
    { name: 'build', steps: 'build', needs: [] },
    { name: 'publish', steps: 'publish', needs: [0] },
  ],
  [{ name: 'deploy', steps: 'docs', needs: [] }],
  [{ name: 'fuzz', steps: 'test', needs: [], failAt: 3 }],
];

function jobState(run: WorkflowRun, seed: JobSeed, index: number, count: number): { status: RunStatus; conclusion: RunConclusion | null } {
  if (run.status === 'completed') {
    if (run.conclusion === 'failure') return seed.failAt !== undefined ? { status: 'completed', conclusion: 'failure' } : { status: 'completed', conclusion: 'success' };
    if (run.conclusion === 'cancelled') return index < count - 1 ? { status: 'completed', conclusion: 'success' } : { status: 'completed', conclusion: 'cancelled' };
    if (run.conclusion === 'skipped') return { status: 'completed', conclusion: 'skipped' };
    if (run.conclusion === 'timed_out') return index === count - 1 ? { status: 'completed', conclusion: 'timed_out' } : { status: 'completed', conclusion: 'success' };
    return { status: 'completed', conclusion: 'success' };
  }
  if (run.status === 'in_progress') {
    if (seed.needs.length) return { status: 'queued', conclusion: null };
    return index === 0 ? { status: 'completed', conclusion: 'success' } : { status: 'in_progress', conclusion: null };
  }
  return { status: run.status === 'waiting' ? 'waiting' : 'queued', conclusion: null };
}

export function jobsFor(run: WorkflowRun): Job[] {
  const wfIndex = WORKFLOWS.findIndex((w) => w.id === run.workflow_id);
  const seeds = JOBS_BY_WORKFLOW[wfIndex] ?? [];
  const runStart = Date.parse(run.run_started_at);
  return seeds.map((seed, i) => {
    const id = run.id * 10 + i;
    const { status, conclusion } = jobState(run, seed, i, seeds.length);
    const startedAt = status === 'queued' || status === 'waiting' ? null : runStart + (seed.needs.length ? 90_000 : 5_000) + i * 1000;
    const names = STEP_NAMES[seed.steps] ?? [];
    let t = startedAt ?? 0;
    let failedSeen = false;
    const steps: JobStep[] = names.map((name, si) => {
      const dur = name === 'Set up job' || name === 'Complete job' ? 2 : si === names.length - 2 ? 1 : 8 + ((si * 13 + i * 7) % 50);
      const s0 = t;
      t += dur * 1000;
      let st: RunStatus = 'completed';
      let co: RunConclusion | null = 'success';
      if (startedAt === null) {
        st = 'queued';
        co = null;
      } else if (status === 'in_progress') {
        if (si === 3) {
          st = 'in_progress';
          co = null;
        } else if (si > 3) {
          st = 'queued';
          co = null;
        }
      } else if (conclusion === 'failure' && seed.failAt !== undefined) {
        if (si === seed.failAt) {
          co = 'failure';
          failedSeen = true;
        } else if (failedSeen && !name.startsWith('Post') && name !== 'Complete job') co = 'skipped';
      } else if (conclusion === 'cancelled' && si >= 3) {
        co = si === 3 ? 'cancelled' : 'skipped';
      } else if (conclusion === 'skipped') {
        co = 'skipped';
      }
      return {
        name,
        status: st,
        conclusion: co,
        number: si + 1,
        started_at: st === 'queued' ? null : new Date(s0).toISOString().replace(/\.\d{3}Z$/, 'Z'),
        completed_at: st === 'completed' ? new Date(s0 + dur * 1000).toISOString().replace(/\.\d{3}Z$/, 'Z') : null,
      };
    });
    const isoT = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, 'Z');
    return {
      id,
      run_id: run.id,
      workflow_name: run.name,
      head_branch: run.head_branch,
      run_url: run.url,
      run_attempt: run.run_attempt,
      node_id: `CR_${id}`,
      head_sha: run.head_sha,
      url: `${API}/actions/jobs/${id}`,
      html_url: `${WEB}/actions/runs/${run.id}/job/${id}`,
      status,
      conclusion,
      created_at: run.created_at,
      started_at: startedAt === null ? null : isoT(startedAt),
      completed_at: status === 'completed' && startedAt !== null ? isoT(t) : null,
      name: seed.name,
      steps,
      check_run_url: `${API}/check-runs/${id}`,
      labels: [seed.name.includes('macos') ? 'macos-latest' : 'ubuntu-latest'],
      runner_id: startedAt === null ? null : 40 + i,
      runner_name: startedAt === null ? null : `GitVault Actions ${40 + i}`,
      runner_group_id: startedAt === null ? null : 1,
      runner_group_name: startedAt === null ? null : 'Default',
      needs: seed.needs.map((n) => run.id * 10 + n),
    };
  });
}

const ESC = '\u001b';

/** A plausible job log: per step, timestamped lines with groups, commands, ANSI colours and errors. */
export function logFor(job: Job): string {
  const out: string[] = [];
  for (const step of job.steps) {
    if (!step.started_at) continue;
    const start = Date.parse(step.started_at);
    let k = 0;
    const line = (text: string) => {
      out.push(`${new Date(start + k * 137).toISOString().replace('Z', '0000Z')} ${text}`);
      k += 1;
    };
    switch (step.name) {
      case 'Set up job':
        line(`Current runner version: '2.321.0'`);
        line('##[group]Operating System');
        line('Ubuntu');
        line('24.04.1');
        line('LTS');
        line('##[endgroup]');
        line('##[group]Runner Image');
        line('Image: ubuntu-24.04');
        line('Version: 20261201.1.0');
        line('##[endgroup]');
        line(`Secret source: Actions`);
        line(`Prepare workflow directory`);
        line(`Prepare all required actions`);
        line(`Complete job name: ${job.name}`);
        break;
      case 'Checkout':
        line('##[group]Run actions/checkout@v4');
        line('with:');
        line(`  repository: {owner}/{repo}`);
        line('  token: ***');
        line('##[endgroup]');
        line('Syncing repository: {owner}/{repo}');
        line('##[command]/usr/bin/git init /home/runner/work/repo/repo');
        line(`Initialized empty Git repository in /home/runner/work/repo/repo/.git/`);
        line(`##[command]/usr/bin/git -c protocol.version=2 fetch --no-tags --prune --no-recurse-submodules --depth=1 origin +${job.head_sha}:refs/remotes/origin/main`);
        line(`HEAD is now at ${job.head_sha.slice(0, 7)} ${job.workflow_name}`);
        break;
      case 'cargo build':
      case 'Build release binaries':
        line('##[group]Run cargo build --workspace --locked');
        line('cargo build --workspace --locked');
        line('shell: /usr/bin/bash -e {0}');
        line('##[endgroup]');
        for (const c of ['gitvault-core', 'gitvault-git', 'gitvault-store-mysql', 'gitvault-api', 'gitvault-server']) line(`${ESC}[1m${ESC}[92m   Compiling${ESC}[0m ${c} v0.5.0 (/home/runner/work/repo/repo/crates/${c})`);
        line(`${ESC}[1m${ESC}[92m    Finished${ESC}[0m \`dev\` profile [unoptimized + debuginfo] target(s) in 1m 12s`);
        break;
      case 'cargo test --workspace':
        line('##[group]Run cargo test --workspace');
        line('cargo test --workspace');
        line('##[endgroup]');
        line(`${ESC}[1m${ESC}[92m     Running${ESC}[0m unittests src/lib.rs (target/debug/deps/gitvault_actions-3f2a)`);
        line('');
        line('running 42 tests');
        for (const t of ['runs::cancel_queued_run', 'runs::rerun_failed_jobs', 'jobs::list_jobs_paginates', 'artifacts::expired_artifact_is_gone']) line(`test ${t} ... ${ESC}[32mok${ESC}[0m`);
        if (step.conclusion === 'failure') {
          line(`test logs::job_logs_redirect ... ${ESC}[31mFAILED${ESC}[0m`);
          line('');
          line('failures:');
          line('');
          line('---- logs::job_logs_redirect stdout ----');
          line(`thread 'logs::job_logs_redirect' panicked at crates/api/gitvault-api-actions/src/runs.rs:512:9:`);
          line(`assertion \`left == right\` failed`);
          line(`  left: ${ESC}[33m404${ESC}[0m`);
          line(` right: ${ESC}[33m302${ESC}[0m`);
          line(`${ESC}[38;5;244mnote: run with \`RUST_BACKTRACE=1\` environment variable to display a backtrace${ESC}[0m`);
          line('');
          line(`test result: ${ESC}[31mFAILED${ESC}[0m. 41 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.21s`);
          line('##[error]Process completed with exit code 101.');
        } else {
          line(`test result: ${ESC}[32mok${ESC}[0m. 42 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.02s`);
        }
        break;
      case 'cargo clippy':
        line('##[group]Run cargo clippy --workspace --all-targets -- -D warnings');
        line('cargo clippy --workspace --all-targets -- -D warnings');
        line('##[endgroup]');
        line(`${ESC}[1m${ESC}[33mwarning${ESC}[0m${ESC}[1m: this \`if\` has identical blocks${ESC}[0m`);
        line(`  ${ESC}[1m${ESC}[94m-->${ESC}[0m crates/core/gitvault-core/src/ids.rs:88:5`);
        line('##[warning]clippy found 1 warning (allowed in CI)');
        line(`${ESC}[1m${ESC}[92m    Finished${ESC}[0m \`dev\` profile target(s) in 41.80s`);
        break;
      case 'npm run build':
      case 'npm run lint':
      case 'npm ci':
      case 'npm test':
        line(`##[group]Run ${step.name}`);
        line(`${step.name}`);
        line('##[endgroup]');
        line(`> gitvault-web@0.0.0 ${step.name.replace('npm run ', '').replace('npm ', '')}`);
        line(`${ESC}[36mvite v8.4.1 ${ESC}[32mbuilding for production...${ESC}[0m`);
        line(`${ESC}[32m✓${ESC}[0m 1832 modules transformed.`);
        line(`See https://docs.gitvault.com/actions for details.`);
        break;
      default:
        line(`##[group]Run ${step.name}`);
        line(`echo "${step.name}"`);
        line('##[endgroup]');
        line(step.name);
        if (step.name.startsWith('Post')) line('Cleaning up orphan processes');
    }
  }
  return out.join('\n') + '\n';
}

export function artifactsFor(run: WorkflowRun): Artifact[] {
  if (run.status !== 'completed' || run.conclusion === 'skipped') return [];
  const wfIndex = WORKFLOWS.findIndex((w) => w.id === run.workflow_id);
  const names = wfIndex === 0 ? ['test-results', 'web-dist'] : wfIndex === 2 ? ['gitvault-linux-x86_64', 'gitvault-macos-arm64'] : [];
  return names.map((name, i) => ({
    id: run.id * 10 + i,
    node_id: `MDg6QXJ0aWZhY3Q${run.id}${i}`,
    name,
    size_in_bytes: [184_320, 2_811_904, 24_117_248, 22_544_384][i + (wfIndex === 2 ? 2 : 0)] ?? 1024,
    url: `${API}/actions/artifacts/${run.id * 10 + i}`,
    archive_download_url: `${API}/actions/artifacts/${run.id * 10 + i}/zip`,
    expired: Date.parse(run.created_at) < NOW - 90 * DAY,
    digest: `sha256:${(run.id * 31 + i).toString(16).padStart(8, '0')}c0ffee5eedbeef0123456789abcdef0123456789abcdef0123456789ab`,
    created_at: run.updated_at,
    updated_at: run.updated_at,
    expires_at: new Date(Date.parse(run.updated_at) + 90 * DAY).toISOString(),
  }));
}

export function annotationsFor(job: Job): Annotation[] {
  if (job.conclusion === 'failure') {
    return [
      {
        path: '.gitvault',
        start_line: 1,
        end_line: 1,
        start_column: null,
        end_column: null,
        annotation_level: 'failure',
        title: null,
        message: 'Process completed with exit code 101.',
        raw_details: null,
      },
      {
        path: 'crates/api/gitvault-api-actions/src/runs.rs',
        start_line: 512,
        end_line: 512,
        start_column: 9,
        end_column: 9,
        annotation_level: 'failure',
        title: 'logs::job_logs_redirect',
        message: 'assertion `left == right` failed\n  left: 404\n right: 302',
        raw_details: null,
      },
    ];
  }
  if (job.name === 'lint' && job.status === 'completed') {
    return [
      {
        path: 'crates/core/gitvault-core/src/ids.rs',
        start_line: 88,
        end_line: 92,
        start_column: 5,
        end_column: 6,
        annotation_level: 'warning',
        title: 'clippy::if_same_then_else',
        message: 'this `if` has identical blocks',
        raw_details: null,
      },
    ];
  }
  return [];
}
