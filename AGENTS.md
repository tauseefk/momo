# Momo Post

## Architecture recommendations

- Recommend the correct, idiomatic approach for the requested behavior. Treat the current implementation as context, not a requirement to preserve, unless the user or documented constraints explicitly require it.
- When evaluating a library or design, identify which existing responsibilities it replaces before proposing integration. Recommend removing redundant components rather than adding adapters or duplicate state solely to keep them.
- Lead with the architectural tradeoff, including what becomes unnecessary. Explain that decision before implementation details, and keep the answer scoped to the question asked.

## Artwork and replay compatibility

- New builds must open old `.momo` files as the same editable artwork. Replaying old JSONL from the same starting stamp must preserve the result, command order and undo groups. Keep history metadata out of `.momo`.
- Version each format independently of the app release. Require a version per `.momo` file. An omitted JSONL command version always means v1. Accept v1 commands with and without `group_id`.
- Check new output against the previous reader. If it rejects the output or interprets it differently, bump the affected format. Even optional fields can break older readers because both formats reject unknown fields. Update `momo draw --help` for command changes.
- Keep one current decoder per format in `momo.rs/src/document/`. Use Serde aliases and defaults when they preserve old behavior. For structural changes, apply small, version-specific transformations in memory on read, then use the current decoder and validation rules. Only rewrite files on explicit save.
- For each format change, preserve old fixtures and add a regression test using input from the previous writer. Verify editable artwork after open → save → reopen, or artwork and group boundaries after replay → undo → redo. Verify unsupported versions leave the document and history unchanged, even on the last line of a batch.

## Local web server

- After adding or changing a feature, run `./build.sh` from the repository root to rebuild the web target before handing it back for testing.
- The user runs the local web server. Never start or restart it, even for verification. Use the running server for browser checks or ask the user to start it if needed. Stop it only when the user asks.

## Writing TODOs.md

- When asked to record a plan in `TODOs.md`, update the relevant section in place and preserve unrelated tasks and their checkbox states. A planning request does not authorize implementation.
- Open the plan with the agreed design and scope. Order numbered phases from the innermost API that actually needs to change outward through its consumers. Put native and web work in separate final phases when both targets need changes.
- Give each phase a Markdown checklist (`- [ ]`). Name the owning module or API, the behavior to implement, and a concrete check with an observable expected result.
- Preserve each agreed TODO verbatim. Check it off only when the work and verification it specifies are complete. Record evidence or remaining gaps beneath the item; leave partially verified items unchecked.
- If a TODO needs to change, notify the user in the thread before editing it. Quote the current item, propose the exact change, explain why, and wait for approval unless the user has already requested that specific change.

## Version control and publishing

- Use **jj** in this colocated Git repository, not a parallel Git commit workflow. Inspect `jj status`, `jj diff`, and `jj log` before changing revisions or bookmarks.
- During development, keep coherent changes in described revisions and use temporary `<bookmark-type>-*` bookmarks for working checkpoints. Keep unrelated work separate.
- Only publish when the user asks. Run `jj git fetch --remote origin` and compare `main` with `main@origin`. Resolve divergence without rewriting published history or overwriting anyone else's work.
- Push only the task's bookmarks to `origin` with `jj git push --remote origin --bookmark <name>` for each bookmark. Preserve the stack. Never push directly to `main`.
- Open one PR per bookmark, starting at the base of the stack. The first PR targets `main`; each subsequent PR targets the preceding bookmark. A single bookmark still gets a PR.
- Only merge when the user asks. From the tip of the stack down, squash-merge each PR into its parent bookmark, one at a time, until only the PR targeting `main` remains.
- Verify that the final PR covers the whole task and passes all required checks, then squash-merge it into `main` as one commit.
- Fetch `origin` again, verify `main@origin` contains the merged commit, then use `jj bookmark forget` to remove the local task bookmarks. Check the automatic GitHub Pages deployment in `.github/workflows/pages.yml` and report the merge and deployment results separately. Do not trigger a deployment manually unless asked.

### Bookmark Types

Use one word prefixes to describe the type of bookmarks.
This list is not exhaustive, use discretion:

- prototype - bookmark representing a short lived test of the viability of an approach
- feat - feature bookmark
- fix - bug fix
- refactor - code refactor
