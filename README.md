# Sentinel

**An intrusion detection system for VALORANT opponents.**

An IDS learns what normal traffic looks like, writes readable signatures for known
behaviour, and raises an alert when something new appears. Sentinel does the same with an
opposing team: it learns their habits from official GRID match data, compares them with
every other team in the dataset, and flags rounds that don't fit their usual play.

**[▶ Live sample report (synthetic data)](https://kaii-k.github.io/sentinel/sample_report.html)**

**[📄 Methodology & backtest results](METHODOLOGY.md)**

The result is a one-page scouting report that a coach can read in 30 seconds before a match.

> Built in Rust with RustRover and Junie for the Cloud9 × JetBrains *Sky's The Limit*
> Hackathon 2026 (Category 1: VALORANT).

---

## What the report shows

| Section | What it answers |
|---|---|
| **Key takeaways** | The 3 biggest statistically significant differences between this team and the league, in plain English, e.g. *"Lotus attack: hits C 70% of the time (league 40%) — stack C"* (illustrative). |
| **Map tendencies** | For each map on attack: site split, median plant time, fast-exec rate and opening-duel win rate, each compared with the league. Cells are bold only when a two-proportion z-test says the difference is real (\|z\| ≥ 1.96). Maps with fewer than 20 rounds are tagged *small sample*. |
| **Signatures** | Mined rules such as *"Ascent · attack · eco → plants B before 0:40 (85%, worst-case ≥62%, league 40%, 2.1×)"* (illustrative). |
| **Anomalies** | Attack rounds that don't match the team's usual pattern on that map, each next to what they *usually* do. These are candidates for prepared or new strats. |

A sample report built from **synthetic** data is in [`docs/sample_report.html`](docs/sample_report.html).
(GRID data and anything derived from it can't be published, see [Data](#data).)

## Performance

Sentinel streams the zstd-compressed GRID event feeds directly, so nothing is unpacked to disk.

| Task | Data | Time |
|---|---|---|
| Parse every VALORANT series in the dataset (`league`) | 857 series, **156.6 GB** decompressed | **≈39 s (≈4 GB/s)** |
| Scout one team end to end (`scout`) | 9 series, 1.6 GB | **0.7 s** |
| FP-Growth rule mining on 300 rounds | — | ≈11 ms |

Measured on a laptop, release build, WSL2. Parsing runs in parallel across series with `rayon`.

## How it works

```
GRID .jsonl.zst ──► streaming parser ──► rounds (one per team perspective)
                                              │
                        features: map, side, economy, score state ─► conditions
                                  site, plant timing, util timing  ─► actions
                                              │
        ┌──────────────────┬──────────────────┼───────────────────┐
   k-means++ sites    FP-Growth rules    league baseline     anomaly scoring
   (all plants)       + Wilson bound     (all other teams)   (per map, attack)
        └──────────────────┴──────────────────┴───────────────────┘
                                              │
                                   HTML scouting report
```

1. **Parsing.** Each feed line holds an envelope with `events`. The parser keeps only the
   fields it needs, reverses undo events (`player-!killed-player`, `game-!ended-round`, …),
   reads economy from the full state snapshot at the end of freezetime, and builds each round
   twice, once from each team's point of view, so every feature is team-relative.
2. **Features.** Each round becomes a set of items. *Conditions* describe the situation
   (map, side, eco / half / full / pistol, score state). *Actions* describe what the team
   did (site, plant timing, 4+ agents using utility before 0:20, first util before 0:05, no
   util before 0:30). Outcomes such as won/lost and opening duels are never used as rule
   actions.
3. **Site detection.** GRID reports plant positions but not site names. Sentinel clusters
   every plant in the dataset per map with deterministic k-means++ (10 restarts, lowest SSE),
   trims outliers per cluster, and warns if two sites look merged. Letters can be corrected
   in `data/site_labels.json`.
4. **Rule mining.** FP-Growth, implemented from scratch on an arena-based FP-tree, finds
   frequent itemsets. Each rule is ranked by the **Wilson lower bound** on its confidence, so
   a 9/9 pattern doesn't outrank a 40/50 one, and by **how much more often than the league**
   the team does it in the same situation.
5. **League baseline.** The same features are computed for every other team in the dataset
   (85k round perspectives). That is what separates "this team always does X" from
   "everyone does X in that situation".
6. **Anomalies.** For each map and side, Sentinel builds a frequency baseline of the team's
   actions and scores every attack round by how surprising it is (weighted, Laplace-smoothed
   −log p). Only rounds where the team planted are flagged.

### Validation

The synthetic generator (`sentinel synth`) plants known habits and labelled anomaly rounds.
Sentinel recovers the planted signatures, and the anomaly detector reaches
**precision 73% / recall 69%** on the labelled rounds, up from 20% / 17% before team-level
features were weighted over individual noise. There are 38 unit tests, including FP-Growth
against a brute-force count and parser tests for undo handling.

## Usage

Requirements: Rust (stable) and a local clone of the hackathon GRID starter repo next to
this one:

```
rustrover_works/
├── sentinel/        ← this repo
└── grid-starter/    ← github.com/cloud9esports/stl-hackathon-2026-grid-starter
```

```bash
# one-time: build the site model and the league baseline from all series (~40 s each)
cargo run --release -- build-sites
cargo run --release -- league --out data/league.json

# scout a team (exact name, as printed by `teams`)
cargo run --release -- teams | head -20
cargo run --release -- scout --team "Cloud9 GC"
# -> report_cloud9_gc.html

# optional: only recent series (rosters change)
cargo run --release -- scout --team "Cloud9 GC" --since 2026-06-01
```

Without GRID data you can still try the full pipeline on synthetic rounds:

```bash
cargo run --release -- synth --team DEMO --rounds 300 --out data/synth.json
cargo run --release -- report data/synth.json --team DEMO --out report.html
```

Other subcommands: `ingest-grid`, `ingest-all`, `mine`, `anomalies`. Run
`cargo run -- --help` for details.

## Data

Sentinel uses the official GRID esports data provided for the hackathon. That data is
licensed only for building hackathon projects. **No GRID data or files derived from it are
committed to this repository**: `data/` and generated reports are git-ignored. The sample
report in `docs/` uses synthetic data.

GRID event feeds © GRID eSports and Riot Games. Sentinel is not affiliated with or endorsed
by Riot Games.

## Built with JetBrains tools

- **RustRover**: editing, navigation, Cargo integration, running tests
- **Junie** (JetBrains AI coding agent): most modules were written through small,
  single-module prompts and then reviewed, built and tested by hand.
  See [`JUNIE_LOG.md`](JUNIE_LOG.md) for the full workflow.

## Project layout

| File | Purpose |
|---|---|
| `src/grid.rs` | Streaming GRID parser (zstd + serde), undo handling, team perspectives |
| `src/features.rs` | Round → condition and action items |
| `src/sites.rs` | k-means++ site detection with trimmed refit |
| `src/mining.rs` | FP-Growth, rules, Wilson bound, league comparison, signatures |
| `src/anomaly.rs` | Per-map baselines and surprise scoring |
| `src/report.rs` | Self-contained HTML report (maud) |
| `src/synth.rs` | Synthetic data with planted patterns for validation |
| `src/main.rs` | CLI |

## License

MIT, see [LICENSE](LICENSE).
