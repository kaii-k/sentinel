# Building Sentinel with Junie

How Sentinel was built: in RustRover, with Junie (JetBrains' AI coding agent) writing most
modules from small prompts, and every change built, tested and reviewed by hand.

## Workflow

1. **One module per prompt.** Each prompt named the files to read first, the exact types
   and function signatures, and the tests to add. Small prompts kept the free Junie Lite
   model accurate (the AI Ultimate license was blocked partway through, so most of the
   project was built on Lite).
2. **Junie writes, I build.** Every prompt said *"Do NOT run cargo"*. Junie ran on Windows
   while the Rust toolchain lives in WSL (Kali), so I built and tested in WSL and pasted any
   errors back.
3. **Tests in every prompt.** Each feature came with unit tests, from the classic FP-Growth
   dataset to a brute-force support check and a handcrafted GRID fixture with undo events.
   That gave 38 tests by the end.
4. **Validate on synthetic data before real data.** A generator plants known habits and
   labelled anomalies, so the analysis could be checked before any GRID data was involved.
5. **Commit after every green step**, so a bad generation could always be rolled back.

## Prompt log

| # | Task | Model | Result | What I had to fix or change |
|---|---|---|---|---|
| 1 | Project scaffold: CLI, model types, module stubs, LICENSE, README | Junie Lite | Worked first time | Junie couldn't run `cargo` (toolchain in WSL), so I moved building to WSL |
| 2 | Synthetic data generator + feature extraction | Junie Lite | Built, test passed | Score diff was impossible early in a map ("down 2" in round 2), fixed in a later prompt |
| 3 | FP-Growth from scratch (arena FP-tree) + tests | Junie Lite | Both tests passed first time | — |
| 4 | Rules (confidence/lift) + `mine` command | Junie Lite | Recovered the planted patterns | Ranking put the strongest rules low; random noise looked confident |
| 5 | Wilson lower bound ranking + signatures | Junie Lite | Planted pattern moved to #1 | — |
| 6 | Anomaly detection v1 | Junie Lite | P 20% / R 17% | First-kill noise drowned out the real anomalies |
| 7 | Weighted team-level features (`exec_agents`) | Junie Lite | **P 73% / R 69%** | — |
| 8 | HTML report (maud) | Junie Lite | Worked | Labels ran together, overlapping signatures; fixed in a follow-up |
| 9 | GRID streaming parser (zstd + serde, undo events, team perspectives) | Junie Lite | 49 real rounds parsed first run | Missed one `Event::Plant` initializer, fixed by hand |
| 10 | Parallel ingest (rayon) + k-means site detection | Junie Lite | 5.4 GB/s | One series failed: `-50` in a `u32` field. I changed GRID integers to `i64` |
| 11 | Exact team matching, context lift, attack-only plants | Junie Lite | — | Real data showed two rosters mixed (Cloud9 and Cloud9 GC) and agent-presence features masquerading as tactics |
| 12 | League baseline over all 857 series | Junie Lite | 156.6 GB in ~40 s | — |
| 13 | Robust site clustering | Junie Lite | — | First fix (global outlier filter) deleted a whole site on 2-site maps; second fix (cluster first, trim per cluster) worked |
| 14 | Significance tests, key takeaways, "Usually" column | Junie Lite | 36 tests green | — |
| 15 | `scout` one-command workflow | Junie Lite | 0.69 s per team | — |

## What worked well

- Junie was strongest when the prompt gave **exact types and signatures**. It also added
  sensible extra tests on its own.
- Writing algorithms like FP-Growth from scratch was reliable when the prompt included a
  known dataset with expected results.
- Junie read the GRID starter repo's `README.md` and `AGENTS.md` before writing the parser,
  which got the format right on the first try.

## Where human judgment mattered

- **Real data exposed modelling mistakes that tests couldn't catch**: mixed rosters, agent
  picks showing up as "tactics", outcome items ranked as tendencies, and plants counted on
  defense. Each needed a domain decision before the next prompt.
- **Statistics**: choosing the Wilson bound, league baselines and z-tests, so the report
  doesn't overstate small samples.
- **Data licensing**: keeping GRID data and anything derived from it out of the repo.

## Tools

- RustRover (editing, Cargo, tests)
- Junie: Junie Lite for almost every prompt; Claude Sonnet 5.6 briefly before the license issue
