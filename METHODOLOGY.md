# Sentinel: methodology

Sentinel treats an opposing VALORANT team the way an intrusion detection system treats
network traffic. It learns a baseline, writes readable signatures for known behaviour,
watches for behaviour it hasn't seen before, and only raises an alert when it can show
the alert means something. This document covers how each step works and how each claim
in the report was tested.

All numbers below come from the official GRID VALORANT data provided for the hackathon:
857 series from 2025–2026 (VCT and Game Changers). No GRID data or files derived from it
are in this repository.

---

## 1. Parsing

**Input.** zstd-compressed JSON Lines event feeds, one per series, about 157 GB once
decompressed.

**Streaming.** Files are decoded line by line (`zstd` + `serde`) into small typed structs
that keep only the fields Sentinel needs. Nothing is unpacked to disk. Series are parsed in
parallel with `rayon`.

**Correctness details**
- **Undo events.** An action prefixed with `!` (for example `player-!killed-player` or
  `game-!ended-round`) reverses the most recent matching event. Sentinel applies these, so
  kills, plants and round boundaries match the final record.
- **Partial state.** Only snapshots with `includesFullState = true` are used for map, team,
  roster and economy. Everything else comes from the events themselves.
- **Round clock.** t = 0 is the end of freezetime, so every timing is measured from the
  start of the action phase.
- **Economy.** The team's loadout value at the end of freezetime, divided by 5, buckets
  each round as eco, half-buy or full-buy. Rounds 1 and 13 are pistol rounds.
- **Two perspectives.** Every round is built twice, once from each team's side, so every
  feature is team-relative (our first kill, our utility, our plant).
- **Robustness.** GRID integers are read as `i64`, because money and loadout deltas can be
  negative. A file that fails to parse is skipped with a warning and doesn't stop the run.

| Task | Data | Time (laptop, release build) |
|---|---|---|
| Parse all series | 857 series, 156.6 GB | ≈39 s (≈4 GB/s) |
| Rolling backtest, all teams | 173 teams, 2,075 test games | ≈25 s |
| Scout one team end to end | ~1.6 GB | ≈0.6 s |

## 2. Features

Each round becomes a set of items.

- **Conditions** describe the situation: map, side, buy type (eco / half / full / pistol)
  and score state (down 2+, close, up 2+).
- **Actions** describe what the team did, counting only its own players:
  - plant site and plant timing (before 0:40, 0:40–1:10, after 1:10), on attack only
  - **fast execute**: 4 or more different agents use utility before 0:20
  - **fast first utility**: the team's first ability before 0:05
- **Outcomes** (round won or lost, opening duel won or lost) are recorded but never used
  as rule actions, because they are results, not tendencies.

Agent-specific utility items were tried and then removed. On real data they only
reflected team composition ("they play Brimstone on Bind"), not tactics.

## 3. Site detection

GRID records where the bomb was planted but not which site it was. Sentinel finds sites
from the data:

1. Collect every plant position in the dataset, per map, across all teams.
2. Run deterministic k-means++ with k = 3 for Haven and Lotus and k = 2 for every other
   map, using 10 restarts and keeping the run with the lowest squared error.
3. Trimmed refit: drop points farther than 4× their own cluster's median distance, then
   refit. A first version filtered outliers before clustering, and on 2-site maps it
   discarded a whole site.
4. Warn if two centroids are closer than 2,500 units, because that means sites merged.
5. Label sites A, B, C by centroid x. Letters can be corrected per map in
   `data/site_labels.json`, and were checked against broadcast footage for the maps shown
   in the demo.

## 4. Rule mining (signatures)

- **FP-Growth**, implemented from scratch on an arena-based FP-tree. It's checked against
  the classic textbook dataset and against a brute-force support count.
- Rules take the form *conditions → one action*, and every signature must include a side.
- **Ranking** uses the **Wilson 95% lower bound** on confidence, so 9/9 doesn't beat 40/50
  on luck.
- **Context lift** compares a rule with the team's own rate on the same map and side.
- **League comparison** computes the same rule for every *other* team in the dataset in the
  same situation. Rules below 1.25× the league rate are dropped. This is what separates
  "this team does X" from "everyone does X there".

## 5. Map tendencies and significance

For each map, on attack and excluding pistol rounds, Sentinel shows site split, median
plant time, fast-execute rate, fast-first-utility rate and opening-duel win rate, each next
to the league rate.

- A **two-proportion z-test** decides whether a difference is real (|z| ≥ 1.96, shown bold).
  Everything else is shown muted as "≈ league".
- Maps with fewer than 20 rounds are tagged *small sample*.

## 6. Rolling backtest: do tendencies predict the next match?

A historical percentage is only useful if it predicts what happens next. Sentinel tests
every tendency **without leakage**:

- For each team, map and test game G, the team's rates are learned only from **earlier**
  games, and the league rates only from other teams' games **before G's date**.
- The prediction is then scored on game G, with the same signal on the same map and side.
- **Kept** signals are the ones Sentinel would show (significant and at least 1.25× or at
  most 0.8× the league). **Filtered** signals are everything else.

Metrics:
- **Gap retained**: OLS slope of (test − league) on (team − league). 1.0 means the
  difference fully persists; 0 means it regresses completely to the league.
- **Brier skill score** per round, against a model that predicts the league rate.
- **Shrinkage**: p = (n·team + k·league) / (n + k), with k chosen per signal type by the
  backtest.

### Results (next game)

| Signal (kept) | Gap retained | Team rate vs league | Shrunk forecast vs league |
|---|---|---|---|
| Fast execute | **0.57** | +0.04 BSS | **+0.09 BSS** |
| All kept signals | 0.44 | −0.03 | **+0.06** |
| Fast first utility | 0.34 | −0.10 | ±0.00 |
| Site share | 0.19 | **−0.15** | ±0.00 |

What this shows:
1. **Execution style persists.** More than half of a team's difference from the league in
   how fast it commits utility shows up again in the next game, and the shrunk forecast
   beats the league baseline.
2. **Raw site percentages mislead.** Predicting next-game site choice from a team's own
   split does 15% worse than assuming the league average. Shrinking with k = 80 removes
   that harm. That's why the report shows a **next-match forecast** ("C 64% → next ~47%")
   instead of the raw percentage, and why execution style is ranked above sites in the
   key takeaways.
3. Pooling the next three games gives the same picture.

## 7. "New this match": zero-day plays

In IDS terms, a zero-day is a signature you've never seen before. Sentinel defines a
**play** as *site + plant timing + execute type* and asks: when a team shows a play it has
never run on that map before, does the play come back?

The test uses all teams, a baseline from earlier games only, and the next three games as
the future window:

| New play's prevalence in the league before G | Came back within 3 games |
|---|---|
| < 2% | 31% |
| 2–5% | 51% |
| 5–10% | 64% |
| > 10% | 78% |

New plays run twice or more in a game came back 66% of the time; plays run once, 55%.

**A negative result we also report.** The surprise-based anomaly score (weighted,
Laplace-smoothed −log p) does **not** predict which new plays return. In every prior-rate
bucket, unflagged rounds came back more often than flagged ones. The most surprising rounds
tend to be broken executes and scrambles. So the report leads with **new plays ranked by
comeback odds**, and the anomaly list is kept below them, collapsed and labelled as
one-offs.

## 8. Validation on synthetic data

`sentinel synth` generates rounds with planted habits and labelled anomaly rounds.
Sentinel recovers the planted signatures. On that data the anomaly detector reaches
precision 73% and recall 69%, up from 20% and 17% before team-level features were weighted
over individual first-kill noise. The project has 60 unit tests, covering FP-Growth against
brute force, undo handling in the parser, date boundaries in the backtest, the shrinkage
maths and k-means outlier trimming.

## 9. Limitations

- **No utility landing positions.** GRID records where an ability was cast, not where it
  landed, so Sentinel makes no claims about landings.
- **Intent isn't observable.** Fakes, lurks and mid-round calls aren't in the data.
- **Small samples.** Some teams play a map only a few times. Sentinel tags small samples,
  shrinks toward the league, and requires enough history before calling a play "new".
- **Site letters are inferred.** They come from clustering and were checked against
  footage only for the demo maps.
- **Rosters change.** `--since` limits a report to recent series.

## 10. How Junie was used

Most modules were written by Junie (JetBrains' AI coding agent) in RustRover from small,
single-module prompts. Each one was then built, tested and reviewed by hand. Several
modelling decisions came from reviewing real output rather than from tests: separating
rosters that shared a name, removing agent-presence features, dropping outcome items from
rules, and fixing site clustering twice. See [`JUNIE_LOG.md`](JUNIE_LOG.md).
