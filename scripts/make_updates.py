"""Build synthetic GTFS-Realtime fixtures with the official protobuf bindings."""

import sys
from datetime import datetime, timezone
from pathlib import Path

from google.transit import gtfs_realtime_pb2 as pb

# The example feed runs in America/New_York. In July, 08:00 local is 12:00 UTC.
STAMP = int(datetime(2026, 7, 15, 11, 55, tzinfo=timezone.utc).timestamp())


def feed() -> pb.FeedMessage:
    message = pb.FeedMessage()
    message.header.gtfs_realtime_version = "2.0"
    message.header.incrementality = pb.FeedHeader.FULL_DATASET
    message.header.timestamp = STAMP
    return message


def trip(msg: pb.FeedMessage, name: str, day: str = "20260715") -> pb.TripUpdate:
    item = msg.entity.add()
    item.id = f"update-{name}-{day}"
    item.is_deleted = False
    update = item.trip_update
    update.trip.trip_id = name
    update.trip.start_date = day
    update.timestamp = STAMP - 3
    return update


def write(folder: Path, name: str, msg: pb.FeedMessage) -> None:
    with (folder / f"{name}.pb").open("xb") as out:
        out.write(msg.SerializeToString(deterministic=True))


def generate(folder: Path) -> None:
    msg = feed()
    change = trip(msg, "T2")
    change.trip.route_id = "R2"
    change.trip.direction_id = 0
    change.trip.start_time = "08:15:00"
    change.delay = -60
    stop = change.stop_time_update.add()
    stop.stop_sequence = 1
    stop.stop_id = "X"
    stop.departure.time = STAMP + 22 * 60
    stop.departure.delay = 45  # Absolute time takes precedence.
    stop.departure.uncertainty = 10
    other = trip(msg, "T1", "20260716")
    other.trip.schedule_relationship = pb.TripDescriptor.CANCELED
    entity = msg.entity.add()
    entity.id = "service-note"
    notice = entity.alert
    notice.active_period.add(start=STAMP - 30, end=STAMP + 7200)
    notice.informed_entity.add(route_id="R2", stop_id="X")
    notice.cause = pb.Alert.CONSTRUCTION
    notice.effect = pb.Alert.SIGNIFICANT_DELAYS
    notice.header_text.translation.add(text="Obras", language="es")
    notice.header_text.translation.add(text="Construction", language="en")
    notice.description_text.translation.add(text="Extra boarding time", language="en")
    write(folder, "delayed", msg)

    msg = feed()
    trip(msg, "T1").trip.schedule_relationship = pb.TripDescriptor.CANCELED
    write(folder, "cancel", msg)

    msg = feed()
    trip(msg, "T1").delay = 60
    trip(msg, "unknown").delay = -60
    write(folder, "mixed", msg)

    msg = feed()
    stop = trip(msg, "loop").stop_time_update.add()
    stop.stop_sequence = 42
    stop.stop_id = "A"
    stop.schedule_relationship = pb.TripUpdate.StopTimeUpdate.SKIPPED
    write(folder, "skipped", msg)
    write(folder, "reset", feed())

    msg = feed()
    msg.header.incrementality = pb.FeedHeader.DIFFERENTIAL
    write(folder, "partial", msg)

    msg = feed()
    msg.header.timestamp -= 1
    write(folder, "older", msg)

    msg = feed()
    msg.header.ClearField("timestamp")
    write(folder, "no-clock", msg)

    msg = feed()
    position = msg.entity.add(id="vehicle").vehicle
    position.trip.trip_id = "T2"
    position.position.latitude = 38.905
    position.position.longitude = -77.040
    position.timestamp = STAMP
    write(folder, "position", msg)

    msg = feed()
    trip(msg, "T1").delay = 60
    trip(msg, "T1").delay = 120
    write(folder, "duplicate", msg)

    msg = feed()
    trip(msg, "T1").trip.schedule_relationship = pb.TripDescriptor.ADDED
    write(folder, "added", msg)


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
