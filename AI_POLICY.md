# AI assistance policy

OmniBar is an open-source project, and contributions may be created with the
help of AI coding assistants. That is welcome — under the same rules as any
other contribution:

- **You are responsible for your PR.** Review every line as if you wrote it.
  "The AI generated it" is never a reason to merge something.
- **Disclose it.** If a change was materially produced by an AI assistant,
  say so in the PR description (which tool, what it touched). Small
  autocomplete-level help does not need disclosure.
- **Security rules do not bend.** AI-generated code must still pass the
  checklist in CONTRIBUTING.md: no secrets logged or returned to the
  frontend, no new network endpoints without review, parsers stay pure and
  fixture-tested.
- **Never paste secrets into prompts or PRs.** No tokens, API keys, cookies,
  OAuth codes, or unredacted provider responses — in code, tests, fixtures,
  screenshots, or issues. Use synthetic values in fixtures.
- **Keep changes small and on-topic.** Giant AI-generated rewrites are hard
  to review and will be asked to split (see the PR size guidance in
  CONTRIBUTING.md).

Maintainers may close PRs that are bulk-generated, unreviewed by their
author, or off-topic, without prejudice to the contributor.
