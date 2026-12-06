/** Seed pages for the mock wiki (src/api/mocks/repo-tabs/wiki.ts). No tokens or real addresses. */
import type { WikiAuthor } from '../../wiki';

export const WIKI_AUTHORS: Record<string, WikiAuthor> = {
  affinepoly: { name: 'affinepoly', email: 'affinepoly@users.noreply.example', login: 'affinepoly' },
  'alice-chen': { name: 'Alice Chen', email: 'alice@users.noreply.example', login: 'alice-chen' },
  'dana-ramos': { name: 'Dana Ramos', email: 'dana@users.noreply.example', login: 'dana-ramos' },
  bkowalski: { name: 'B. Kowalski', email: 'bk@users.noreply.example', login: 'bkowalski' },
};

interface Seed {
  path: string;
  content: string;
  /** Newest first. */
  revisions: { message: string; author: string; daysAgo: number }[];
}

export const WIKI_SEED: Seed[] = [
  {
    path: 'Home.md',
    content: `Welcome to the **GitVault** wiki! This is where the team keeps the roadmap, operating notes and
the guides that do not belong in the repository README.

## Start here

- [[Getting started]] walks through a local checkout, the toolchain and the first build.
- [[Configuration]] lists every environment variable the server reads.
- [[API Reference]] explains the REST conventions shared by all endpoints.
- [[Deploying with Docker]] covers the container image and the compose file.

## Project status

| Area | Status | Owner |
| --- | --- | --- |
| Git storage | Stable | @alice-chen |
| REST API | Beta | @affinepoly |
| Web frontend | In progress | @dana-ramos |

> **Note:** pages are plain Markdown files in the \`.wiki.git\` repository, so you can also clone the wiki
> and edit it locally.

## Contributing to the wiki

Anyone with write access can edit pages. Keep each page focused on one topic and link related
pages with \`[[Page Name]]\` links. See [[Release process]] before changing anything under *Operations*.
`,
    revisions: [
      { message: 'Add project status table', author: 'affinepoly', daysAgo: 2 },
      { message: 'Link the Docker guide', author: 'dana-ramos', daysAgo: 9 },
      { message: 'Mention the wiki clone URL', author: 'alice-chen', daysAgo: 21 },
      { message: 'Initial Home page', author: 'affinepoly', daysAgo: 64 },
    ],
  },
  {
    path: 'Getting-started.md',
    content: `## Requirements

- Rust (stable) and \`cargo\`
- Node.js 22 or newer for the web frontend
- Git 2.40 or newer

## Build

\`\`\`sh
git clone http://127.0.0.1:8080/dev/hello.git
cd hello
cargo build --workspace
\`\`\`

### Running the server

\`\`\`sh
GITVAULT_BIND=127.0.0.1:8080 cargo run -p gitvault-server
\`\`\`

### Running the web frontend

\`\`\`sh
cd web && npm install && npm run dev
\`\`\`

## Next steps

Read [[Configuration]] and the [[FAQ]].
`,
    revisions: [
      { message: 'Document the web dev server', author: 'dana-ramos', daysAgo: 5 },
      { message: 'Initial getting started guide', author: 'affinepoly', daysAgo: 40 },
    ],
  },
  {
    path: 'Configuration.md',
    content: `The server is configured through environment variables.

| Variable | Default | Meaning |
| --- | --- | --- |
| \`GITVAULT_BIND\` | \`127.0.0.1:8080\` | Address the HTTP server listens on |
| \`GITVAULT_GIT_ROOT\` | \`./repos\` | Where bare repositories are stored |
| \`GITVAULT_API_BASE\` | (derived) | Public base URL used in API responses |

## Logging

Set \`RUST_LOG=info\` (or \`debug\`) to change the log level.
`,
    revisions: [{ message: 'Add the configuration table', author: 'alice-chen', daysAgo: 12 }],
  },
  {
    path: 'API-Reference.md',
    content: `## Conventions

- All responses are JSON with snake_case keys.
- Lists are paginated with \`page\` and \`per_page\`; the \`Link\` header has the other pages.
- Errors use \`{message, documentation_url, status}\`.

## Authentication

Send \`Authorization: token <token>\`. Requests without a token only see public data.

## Rate limits

Every response carries the \`X-RateLimit-*\` headers.
`,
    revisions: [
      { message: 'Rate limit headers', author: 'bkowalski', daysAgo: 3 },
      { message: 'Authentication section', author: 'affinepoly', daysAgo: 30 },
      { message: 'Initial API conventions', author: 'affinepoly', daysAgo: 45 },
    ],
  },
  {
    path: 'Deploying-with-Docker.md',
    content: `## Image

The release workflow publishes a multi-arch image for every tag.

## Compose

\`\`\`yaml
services:
  gitvault:
    image: gitvault/server:latest
    ports: ["8080:8080"]
    volumes: ["./repos:/data/repos"]
\`\`\`
`,
    revisions: [{ message: 'Compose example', author: 'dana-ramos', daysAgo: 8 }],
  },
  {
    path: 'FAQ.md',
    content: `### Can I import an existing repository?

Yes: push it to a new empty repository.

### Where are the wiki pages stored?

In the \`<repository>.wiki.git\` repository next to the code repository.
`,
    revisions: [{ message: 'Two common questions', author: 'alice-chen', daysAgo: 15 }],
  },
  {
    path: 'Release-process.md',
    content: `1. Update the changelog.
2. Tag the release (\`vX.Y.Z\`).
3. Wait for the release workflow, then publish the draft release.
`,
    revisions: [{ message: 'Release checklist', author: 'affinepoly', daysAgo: 18 }],
  },
  {
    path: 'Troubleshooting.md',
    content: `## The server does not start

Check that \`GITVAULT_BIND\` is free and that \`GITVAULT_GIT_ROOT\` is writable.
`,
    revisions: [{ message: 'Startup problems', author: 'bkowalski', daysAgo: 26 }],
  },
  {
    path: '_Sidebar.md',
    content: `**Guides**

- [[Home]]
- [[Getting started]]
- [[Deploying with Docker]]

**Reference**

- [[Configuration]]
- [[API Reference]]
`,
    revisions: [{ message: 'Add sidebar', author: 'affinepoly', daysAgo: 20 }],
  },
  {
    path: '_Footer.md',
    content: `Questions? Open an issue or ask in the [[FAQ]].`,
    revisions: [{ message: 'Add footer', author: 'affinepoly', daysAgo: 20 }],
  },
];
