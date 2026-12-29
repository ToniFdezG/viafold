# Assign riders to the first suitable line

Use this model to ask how riders might split across competing services
if they arrived at a platform without consulting the timetable. Estimate
the mean travel time and the load on each part of each line. For an
actual departure, an arrival deadline or the capacity of a particular
vehicle, use [timetable assignment](assignment.md).

## Work through a transfer

Twelve passengers travel from A to B via H. Count departures at the
start of each vehicle trip from 08:00 up to, but excluding, 08:30.
The [test network](../scripts/make_network_cases.py) has three lines
competing for the A to H leg and one onward train service.

| Service | Departures in 30 minutes | Ride to H | Riders |
| --- | ---: | ---: | ---: |
| 1, every 10 minutes | 3 | 600 s | 4 |
| M, every 5 minutes | 6 | 660 s | 8 |
| X, every 100 seconds | 18 | 900 s | 0 |

Waiting only for line 1 costs 300 seconds on average. Accepting either
1 or M cuts this to 100 seconds. The ride now takes an average of
`(3 × 600 + 6 × 660) / 9 = 640` seconds, including the stop on M.
Even boarding X immediately would take longer than the 740 seconds
for the two-line strategy. X gets no riders.

At H there are two onward departures in the band. With no change
margin and no extra walk, allow 450 seconds of waiting and 900 on
board. The group now accounts for **24 boardings and 12 transfers**.
Each rider expects 550 seconds of waiting, 1,540 on board and two
seconds of access and egress on this grid. The
[regression tests](../tests/frequency_assignment.rs) also remove one
of the onward departures for riders arriving on M. The best inbound
strategy then changes to line 1 alone.

## Interpret the estimate

This is a stationary model in the tradition of
[Spiess and Florian's optimal strategies](https://doi.org/10.1016/0191-2615%2889%2990034-9).
The following choices specify Viafold's implementation.

- A service band is a half-open interval of `W` seconds on the query
  clock. Count scheduled starts and exact frequency starts inside it.
  For a headway without published departures, divide the seconds of
  overlap by the headway. A partial interval can contribute 1.5 starts.
- Pool starts sharing a pattern, direction and boarding permissions.
  Average running times and intermediate dwell with these counts.
  Preserve separate alternatives for trip-specific transfer rules and
  scheduled vehicles that can continue under another trip ID.
- Apply those same rates at every call and every transfer, even if a
  trip reaches that platform later. This deliberately smooths bursts,
  gaps, synchronized changes and the end of service. The model cannot
  establish whether two actual runs meet. A very short band can make a
  single start look frequent. Check the effect of shifting or widening it.
- Wait on **one platform**. Different feed or stop IDs remain distinct
  even at the same coordinates. Each permitted visit on a loop gives a
  separate boarding opportunity. Correlation between arrivals, vehicle
  capacity and crowding do not enter the calculation.
- For a set of acceptable lines with counts `nᵢ`, use
  `N = sum(nᵢ)`. The expected wait is `W / (2 × N)` by default, or
  `W / N` under the full-headway policy. Choose the first arrival with
  shares `nᵢ / N`. Add the initial boarding margin separately.
- At a change, consider the cost of the directed walk, route and trip
  bans, published minima and the configured margin. Choose one time to
  be ready, then accept only services permitted by that time. A later
  threshold can make more lines available. The model does not switch
  strategies halfway through a wait.
- A [through vehicle](protocol.md#staying-on-board) follows its dated
  connections, even past the end of the band. Attribute on-board dwell
  to the continuing section. Count a new boarding only if the rider
  gets off and boards again. A delay or cancellation can break the link.

Minimize expected door-to-door seconds within the walking and boarding
limits. Compare the mean with the **inclusive** trip duration limit.
Some individual paths in the mix may take longer. On an exact time
tie prefer fewer expected boardings, then less walking. Retain the
first equal plan in scan order. Omit a marginal line that leaves the
best time unchanged. A direct walk counts as zero boardings. A transit
result is always an estimate, even on a wholly scheduled network.

## Inspect the kernel

Run `cargo test --locked --test frequency_assignment` from the checkout.
The [native call](../crates/kernel/src/itinerary/options/frequency/mod.rs)
takes a network, `FrequencyDemand` records in **latitude, longitude**
order, `window_s` and `TripOptionsParams`. Supply transit modes,
walking access and egress, a service date and one to eight rides.
Enable estimates. Each record supplies its own `start_s`. The time
criterion and one strategy are implicit. Fare constraints and deadlines
are invalid.

`FrequencyResult.pairs` follows input order. Each reachable pair has
mean walking, waiting and riding seconds and an expected boarding
count, which can be fractional. A missing pair is unreachable under
the model. The pooled `rides` are unordered weighted intervals between
zero-based pattern positions. Use `sample_trip` only to look up that
pattern's calls and direction on the same snapshot. It identifies no
departure for the group. Sum weights where `first` is true to count
transit riders. Sum where `stay_seated` is false to count boardings.
Sum where `alights` is true to check the exits.

## Check the limits

The native request accepts 1 to 65,536 positive finite weights and
bands within the first 48 service hours. It bounds the network at one
million stops, active calls including continuation trees at one million
per band, access legs at one million per destination, retained ride
choices at two million per solve and weighted sections at one million
per call. It permits 16 million constrained boarding checks per solve
and 262,144 verified transfer walks per call. Numeric overflow, an
unrepresentable positive share, cancellation or exhausted limits fail
the request. Discard partial output on any error.
