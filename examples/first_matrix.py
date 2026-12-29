import viafold

day = 20260715
alpha = (-77.05, 38.900)
transfer = (-77.04, 38.905)
bravo = (-77.03, 38.910)
limits: viafold.Limits = {
    "walk_minutes": 5,
    "trip_minutes": 60,
    "rides": 2,
}

with viafold.example_network() as graph:
    rows = graph.matrix(
        date=day,
        departures_s=[28500, 28800],
        origins=[alpha],
        destinations=[transfer, bravo],
        limits=limits,
    )
    print("Minutes to [Transfer, Bravo]")
    for time, row in zip(["07:55", "08:00"], rows, strict=True):
        print(time, row["minutes"])

    trip = graph.route(
        date=day,
        at_s=28500,
        origin=alpha,
        destination=bravo,
        limits=limits,
    )
    if trip is not None:
        clock = graph.clock(
            date=day,
            times=[{"at_s": trip["arrival_s"]}],
        )
        print("Arrival", clock["times"][0]["local"])
