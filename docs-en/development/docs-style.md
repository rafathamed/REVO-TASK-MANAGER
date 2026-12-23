# Documentation style

This page defines the structure, wording, formatting, and validation rules for REVO documentation in docs/, docs-en/, the root README.md, and public Markdown files. Run pnpm docs:lint before submitting documentation changes.

## Languages and scope

- The root README.md contains the project overview, system requirements, build entry point, and documentation links.
- docs/ is written in Simplified Chinese; docs-en/ provides the English documentation.
- REVO is a Windows desktop application. This repository does not contain a product website or website deployment pipeline; GitHub renders the Markdown documentation.
- AGENTS.md contains contributor and automation-agent rules. LICENSE, NOTICE.md, and THIRD-PARTY-NOTICES.txt are legal notices and must not be casually rewritten.

## Page structure

- Use one H1 per page. Use H2 headings for main topics and H3 headings for steps or subtopics.
- Keep headings short and searchable. When changing a linked heading, update every reference.
- Number steps in execution order; use bullets for parallel conditions.
- Avoid repeating the same explanation. Put details in a dedicated guide and keep index pages concise.

## Links and paths

- Use relative paths for repository files and ensure that the target file and heading anchor exist.
- Keep external links only when they are necessary resources used or maintained by REVO. Do not add links to the removed Argus website, proxies, mirrors, or community services.
- Release and update documentation must point to REVO GitHub Releases.
- Never include signing keys, tokens, personal email addresses, or other secrets.

## Formatting and accessibility

- Use fenced code blocks with a language tag; prefer powershell, bash, json, or rust for command examples.
- Use inline code for paths, filenames, settings, commands, and code symbols.
- Use tables only for compact comparisons; use lists for long mobile-unfriendly content.
- Images need descriptive alternative text and paths to files that exist in the repository.
- Avoid repeated blank lines, bare URLs, overly long sentences, and unnecessary emphasis.

## Validation

Run pnpm docs:lint. For application copy, also run pnpm i18n and pnpm lint. For code changes, run the relevant Rust and JavaScript tests.
