# Independent routing results

The [transit cases](../reference.rs) and [street cases](../streets.rs)
use only the generated networks in [fixtures](../fixtures). The
expected rows came from the unmodified [routing kernel](../../THIRD_PARTY.md)
at revision `a20884e13de6a11b63ade3baabeee16213844ce5`. We ran both
implementations on the same inputs before recording the reference rows.
No external routing library is needed to run the tests.

The [scheduled overtaking case](schedules.rs) separately enumerates
eligible rides from the timetable for each destination. It checks
arrival seconds, whole minutes and cutoff scores without a saved
reference row. Keep this check independent of both routers.

Each file contains a list of distinct `rows`. A case lists their
zero-based indices in output order. Repetition and order matter. In
a point matrix `null` means unreachable. Times are integer minutes.

| File | Case key | One row |
| --- | --- | --- |
| [matrix](matrix.json) | Feed index and parameter index | All destinations and percentiles at one origin |
| [batch](batch.json) | Feed index and departure second | The same, including the repeated destination |
| [scores](scores.json) | Feed index and departure second | Opportunity totals for each column and percentile |
| [surface](surface.json) | Feed index and zoom | Cell count and pairs of cell index and minutes. Unlisted cells have the unreachable value `i32::MAX` |
| [street](street.json) | PBF index and mode | Times from one origin to all destinations |
| [issues](issues.json) | List in the feed order of the validation test | All diagnostics in source order, including absent fields and original line numbers |

For an independent refresh, check out `7bd29b5` in a separate directory.
Run `cargo test --locked --test reference --test streets` there. Capture
only the reference values at each equality assertion. Record full
matrices before slicing chunks. For surfaces read each origin then its
sorted percentiles. Check repeated clocks and worker counts against the
same rows. Intern identical rows in first-use order under sorted case
keys. Diff the decoded cells and reduce any disagreement to a small
example before updating these files. Regenerating expectations from
the code under test would conceal regressions.
