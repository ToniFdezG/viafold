# Where should two clinics open?

Six neighborhoods have 100 residents each. Three buildings could host
a clinic. A resident is covered when the trip to at least one clinic
takes **at most ten minutes**. Each row is a trip from home to a site.
The travel times in this example are synthetic.

| Neighborhood | Central | West | East |
| --- | ---: | ---: | ---: |
| 0 | **6** | **8** | 14 |
| 1 | **4** | **7** | 13 |
| 2 | **5** | 12 | **8** |
| 3 | **9** | 16 | **9** |
| 4 | 13 | **10** | 17 |
| 5 | 14 | 18 | **10** |

Central covers four neighborhoods. Once it opens, either remaining site
adds just one. Opening **West and East** covers all six. This small
example also shows why the first choice in a greedy search can matter.

Run the [Rust example](../examples/facilities.rs) from the workspace.

```sh
cargo run --locked --example facilities
```

The example disables swaps to expose the greedy choice. It asks for a
proof with a limit of 100 search nodes and checks the result against
the table. Columns are numbered from zero, so `[1, 2]` means West and
East. With 30 appointments at West and 60 at East, neighborhoods 0, 1
and 4 have 0.1 appointments per person and the other three have 0.2.

## Use a network

Viafold accepts a [cost query over the stream or HTTP](protocol.md#facilities-and-catchments)
and a [typed Python query](python.md#select-sites-using-a-journey-clock).
Use a minute matrix to study a percentile or a journey matrix for a
door-to-door threshold in seconds. Report coverage together with the
cost resolution and the number of missing pairs. Both interfaces
construct the site columns while routing, with no intermediate file.

## Choose a question

| Objective | Model | Decision |
| --- | --- | --- |
| Cover as much demand as possible within a time standard | `max_cover` | Up to a specified number of new units |
| Meet a target share with few new sites | `set_cover` | Stop at the target, then try removing redundant sites |
| Reduce total demand-weighted travel time | `p_median` | Place up to a specified number of sites |
| Shorten the longest trip for residents with positive demand | `p_center` | Break equal worst times by the weighted total |

All models account for existing facilities first. Existing sites stay
open. Report residents who can reach no candidate or existing site
separately. For covering models this includes residents who cannot
reach any site within the cutoff. Partial set cover uses **total**
demand for its target, so compare actual coverage with the target
even when every reachable neighborhood is served.

For the time models a neighborhood that can reach some candidate
but no selected site incurs a penalty. By default this is twice the
largest finite cost, or one when all costs are zero. An explicit
penalty must exceed every finite cost. The nearest open site is still
absent when the resident cannot reach it.

## Interpret the result

- The default is greedy selection with local improvements. Results
  are deterministic. The tie break in greedy selection is the lowest
  site index. A successful local search can still miss a better set.
- For uncapacitated maximum coverage with zero minimum gain, set
  `exact_node_limit` to a positive integer to require a proof. Up to 64
  candidate sites are allowed, in addition to the existing sites.
  [Branch and bound](../crates/kernel/src/location/cover/exact.rs) visits
  subsets in candidate order. A branch can cover at most the residents
  reached by the union of its chosen and remaining sites. Equal scores
  retain the incumbent. Exhausting the node limit produces an error.
  The proof applies to the supplied costs, cutoff and demand weights.
- With capacities, each new unit can serve up to the capacity at its
  site. The same candidate can host several units. Existing units serve
  first, then each new unit serves nearest demand first. Demand may be
  split. Read `flows` and `served` to see the allocation. A nearest
  open site alone cannot establish that it has room. This greedy
  allocation has no optimality certificate.
- To distribute a budget among groups, supply a nonincreasing marginal
  coverage curve for each group. `allocate_budget_with` honors eligibility,
  priority tiers and weights. Choose total gain or the lowest covered
  share. Check the units assigned and any unused budget.

## Measure supply relative to demand

For each facility, multiply demand by the travel weight and sum over
residents. Divide the facility's supply by this sum. For each neighborhood
add the ratios of the facilities it can reach, multiplied by the same
weights. A facility with no weighted demand contributes to `unreached_supply`.
As a check, the demand-weighted sum of the neighborhood indices plus
unreached supply should equal total supply within floating-point tolerance.

`floating_catchment` accepts step, exponential, fixed exponential, linear
and logistic weights. Its step rule **includes** the cutoff. The
[accessibility](protocol.md#accessibility) step rule counts opportunities
strictly before the cutoff. For a smooth decay, compute trips far enough
beyond the cutoff to include the tail that matters to the study.

## Prepare costs in Rust

Use `viafold::kernel::CostTable` with rows for demand points and columns
for sites. Choose a single departure and percentile. Keep the direction
of travel even on one-way streets.

| Input | Constructor | Missing pair |
| --- | --- | --- |
| Detailed journey seconds | `SecondRows::new`, `push`, `finish` | `None` |
| Borrowed integer matrix rows | `MinuteRows::new`, `push`, `finish` | `None` |
| A row-major integer matrix | `CostTable::from_minutes` | `None` |
| Fractional costs in row order | `CostTable::from_dense` | NaN or positive infinity |
| Sparse demand, site and cost columns | `CostTable::from_pairs` | Omitted pair |

A zero is a reachable trip. Each integer pair stores two 32-bit values
in a site column. Streaming retains reachable costs and column allocation
overhead after each routing chunk is released. Fractional minutes stay
in double precision. For a standard measured in metres, `distance_pairs`
takes **(longitude, latitude)** and returns great-circle distances.
Use those distances and a cutoff in metres together for siting. Avoid
time decay on a distance table.

[Tests](../crates/kernel/src/location/tests.rs) compare every binary
three-by-three table against all subsets, with and without fixed sites.
They also cover distance wraparound, missing data and supply conservation.
