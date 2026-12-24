# Skills and Agent Workflow

`AGENTS.md` is the contract and sets the order of work. This says where the skills
it names come from, and how far each one applies here.

| Skill | Use it for | Where it stops |
|---|---|---|
| [Superpowers](https://github.com/obra/superpowers) | Brainstorming, plans, TDD, debugging, review, verification | Process first, then the skills below |
| [PlanetScale database skills](https://github.com/planetscale/database-skills) | Schema, indexes, transactions, migrations, query plans | HomeCloud is self-hosted: use the PostgreSQL advice, not the hosting advice |
| [Vercel Web Interface Guidelines](https://github.com/vercel-labs/web-interface-guidelines) | Every UI change | — |
| [Taste](https://github.com/Leonxlnx/taste-skill) | Photos, Memories, shares, onboarding | Not the file list. The version for this project is `.claude/skills/taste/SKILL.md`, and it wins |
| [Spartan AI Toolkit](https://github.com/c0x12c/ai-toolkit) | React, Next.js, security and browser test checks | Take only the packs that apply |
| [Anthropic code-simplifier](https://github.com/anthropics/claude-plugins-official/tree/main/plugins/code-simplifier) | Recently changed code, once tests pass | Never a reason to change behaviour, APIs, permissions or data rules |

Where a skill and a document in this repository disagree, the repository wins.
Skills change upstream, so read the current version.

## Plans

A plan is `docs/superpowers/plans/YYYY-MM-DD-<feature>.md`. Each task in it can be
tested on its own and names its files, its test commands and where it is committed.
The pull request that ships the work deletes the plan. Lasting decisions go in
`docs/adr/`.

## Reporting

Say what was implemented, each check that was run with its result, what it means for
security and data, what it means for people using it, and what is left. Do not write
"done" or "fixed" without that evidence.
