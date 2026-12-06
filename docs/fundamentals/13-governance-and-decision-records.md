# 13. Governance and decision records

Status: Proposed
Source: the fundamentals 01 to 12 in this directory, and the open questions each one lists. Repository structure is in `/work/rust/`.

## Problem

Fundamentals are written one at a time, and each lists open questions. Without a process:

- an open question can be answered in a PR or a chat, and the fundamental still says "Open";
- a later fundamental can contradict an earlier one without anyone noticing;
- "Proposed" never becomes "Accepted", so nobody knows which rules are binding;
- the legacy facts a fundamental cites (file counts, line numbers) go stale.

## Decision

1. **Each fundamental is a decision record.** It has a number, a title, a status, and the date it changed status. Statuses are `Proposed`, `Accepted`, `Superseded by NN`, and `Rejected`. Only `Accepted` records are binding.
2. **Accepting a record needs an owner.** Each fundamental names one accountable owner and the reviewers it needs. Acceptance is a recorded approval from the owner, not a silent merge.
3. **Open questions are closed in the record.** When a question is answered, the answer goes into the fundamental's text with the date and the decider. The question is moved to a "Resolved" list, not deleted, so the reasoning stays visible.
4. **Changes are supersessions, not edits.** A binding fundamental is not rewritten in place. A new record supersedes it, and the old one keeps its text and points to its successor. This keeps the history of why the rules changed.
5. **Facts cite a snapshot.** Any count or path a fundamental relies on is marked with the source and the pin (fundamental 12's `git_sha`). A count without a pin is treated as an estimate.
6. **Cross-references are checked.** Each `Depends on` list must point to a record that exists and is at least `Proposed`. A record that depends on a `Rejected` or `Superseded` record is flagged for review.
7. **Conflicts go to the owners.** Two binding records that disagree are a defect. The later one must supersede the earlier one, or the disagreement is raised with both owners before either is accepted.
8. **Index is generated.** The `README.md` table is produced from each record's header, so it cannot drift from the files.
9. **The plan is reviewed on a fixed cadence.** Every two weeks, open questions are listed by age and owner. A question open for more than four weeks is escalated to its owner.

## Record template

```
# NN. Title
Status: Proposed | Accepted (YYYY-MM-DD, owner) | Superseded by NN | Rejected
Owner: <name or role>
Source: <files and pinned revision>

## Problem
## Decision
## Consequences
## Open questions
- [ ] question (owner, opened YYYY-MM-DD)
## Resolved
- question: answer (decider, YYYY-MM-DD)
## Depends on
```

## Consequences

- Binding rules are clear. Anyone can tell whether a rule is final.
- Answering a question takes a recorded decision, which costs a little time and buys traceability.
- Supersession keeps history at the cost of more files.
- Requiring a named owner for each record means the rollout is blocked until owners exist. That is intended.

## Open questions

- [ ] Who are the owners for fundamentals 01 to 12? (platform lead, storage lead, security, API, and so on; to be named by the user)
- [ ] Is acceptance by owner sign-off enough, or does any record need a second approver? (owner)
- [ ] Where do resolved questions from fundamentals 01 to 12 move, and do they get their own record? (owner of 13)

## Depends on

- 12. Legacy adoption plan (the pin that facts cite).
