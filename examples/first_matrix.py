import viafold as vf

day = 20260715
alpha = (-77.05, 38.900)
transfer = (-77.04, 38.905)
bravo = (-77.03, 38.910)
places = [transfer, bravo]
starts = [28500, 28800]
labels = ["07:55", "08:00"]
columns = "[Transfer, Bravo]"
limits: vf.Limits = {
    "walk_minutes": 5,
    "trip_minutes": 60,
    "rides": 2,
}

with vf.example_network() as net:
    rows = net.matrix(
        date=day,
        departures_s=starts,
        origins=[alpha],
        destinations=places,
        limits=limits,
    )
    print("Minutes to", columns)
    for at, row in zip(
        labels,
        rows,
        strict=True,
    ):
        print(at, row["minutes"])

    trip = net.route(
        date=day,
        at_s=starts[0],
        origin=alpha,
        destination=bravo,
        limits=limits,
    )
    if trip is not None:
        end = trip["arrival_s"]
        clock = net.clock(
            date=day,
            times=[
                {"at_s": end},
            ],
        )
        times = clock["times"]
        stamp = times[0]["local"]
        print("Arrival", stamp)
