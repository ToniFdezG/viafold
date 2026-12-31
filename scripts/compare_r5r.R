# Cross-check whole-minute matrices with the data installed by r5r.
# Run this as a separate Rscript process. Only aggregate differences are printed.
options(java.parameters = "-Xmx3G")
Sys.setenv(TZ = "America/Sao_Paulo")
suppressPackageStartupMessages(library(r5r))
suppressPackageStartupMessages(library(data.table))
args <- commandArgs(trailingOnly = TRUE)
stopifnot(length(args) == 1L, as.character(packageVersion("r5r")) == "2.5.0")
cli <- normalizePath(args[[1]], mustWork = TRUE)

# Keep missing pairs separate from zero minutes. An omitted r5r pair is unreachable.
score <- function(sample, setting, percentile, vf, ref, n) {
  both <- !is.na(vf) & !is.na(ref)
  delta <- vf[both] - ref[both]
  # Count grid points, including the origin if reachable. The cutoff is inclusive.
  reachable <- function(x) rowSums(matrix(!is.na(x) & x <= 45L, nrow = n, byrow = TRUE))
  impact <- reachable(vf) - reachable(ref)
  data.frame(
    sample, setting, percentile, pairs = length(vf), both = sum(both),
    vf_only = sum(!is.na(vf) & is.na(ref)), r5_only = sum(is.na(vf) & !is.na(ref)),
    vf_shorter = sum(delta < 0), vf_longer = sum(delta > 0),
    max_abs_minutes = if (any(both)) max(abs(delta)) else NA_integer_,
    fewer_at_45 = sum(impact < 0), more_at_45 = sum(impact > 0),
    max_abs_count = max(abs(impact))
  )
}

compare <- function(sample, streets = NULL, observe = NULL) {
  source <- system.file("extdata", sample, package = "r5r", mustWork = TRUE)
  scratch <- tempfile()
  input <- file.path(scratch, "input")
  stopifnot(dir.create(input, recursive = TRUE))
  on.exit(unlink(scratch, recursive = TRUE))
  prefix <- file.path(source, sample)
  feeds <- list.files(source, pattern = "[.]zip$", full.names = TRUE)
  if (is.null(streets)) streets <- paste0(prefix, "_osm.pbf")
  stopifnot(length(feeds) > 0L, all(file.copy(feeds, input)),
            file.copy(streets, file.path(input, "map.osm.pbf")))
  pts <- fread(paste0(prefix, "_hexgrid.csv"), select = c("id", "lon", "lat"))
  pts$id <- as.character(pts$id)
  stopifnot(!anyDuplicated(pts$id), !anyNA(pts))
  xy <- unname(as.matrix(pts[, .(lon, lat)]))
  n <- nrow(pts)
  graph <- file.path(scratch, "network.viafold")
  stopifnot(system2(cli, c("build", shQuote(input), shQuote(graph)),
                    stdout = FALSE) == 0L)
  net <- build_network(input)
  on.exit(stop_r5(net), add = TRUE, after = FALSE)

  run <- function(setting, at, window, draws, qs) {
    walk <- setting == "walk"
    q <- list(op = "matrix", date = 20190515L, departures_s = I(at),
              mode = if (walk) "walk" else "transit", origins = xy, destinations = xy,
              limits = list(threads = 2L, seed = 1729L, rides = 3L,
                            walk_kmh = 3.6, walk_minutes = 20L, trip_minutes = 120L))
    if (!walk) {
      q$sampling <- list(window_minutes = window, draws_per_minute = draws,
                         percentiles = I(qs))
    }
    request <- file.path(scratch, "request.ndjson")
    reply <- file.path(scratch, "reply.ndjson")
    writeLines(jsonlite::toJSON(q, auto_unbox = TRUE, digits = NA), request)
    status <- system2(cli, c("stream", shQuote(graph)), stdin = request, stdout = reply)
    stopifnot(status == 0L)
    lines <- readLines(reply)
    count <- n * length(qs)
    stopifnot(length(lines) == count + 1L)
    end <- jsonlite::fromJSON(lines[count + 1L])
    stopifnot(identical(end$type, "end"), identical(end$rows, count))
    rows <- lapply(lines[seq_len(count)], jsonlite::fromJSON)
    for (i in seq_len(count)) {
      row <- rows[[i]]
      stopifnot(identical(row$type, "row"), identical(row$sample, 0L),
                identical(row$departure_s, at),
                identical(row$origin, (i - 1L) %/% length(qs)),
                identical(row$percentile, sort(qs)[(i - 1L) %% length(qs) + 1L]),
                length(row$minutes) == n)
    }

    r <- travel_time_matrix(
      net, pts, pts, mode = if (walk) "WALK" else c("WALK", "TRANSIT"),
      departure_datetime = as.POSIXct("2019-05-15 00:00:00", tz = "America/Sao_Paulo") + at,
      time_window = window, draws_per_minute = draws, percentiles = qs,
      seed = 1729L, n_threads = 2L, progress = FALSE, max_walk_time = 20L,
      walk_speed = 3.6, max_trip_duration = 120L, max_rides = 3L
    )
    idx <- (match(r$from_id, pts$id) - 1L) * n + match(r$to_id, pts$id)
    stopifnot(!anyNA(idx), !anyDuplicated(idx))
    do.call(rbind, lapply(sort(qs), function(p) {
      column <- sprintf("travel_time_p%02d", p)
      stopifnot(column %in% names(r))
      ref <- rep(NA_integer_, n * n)
      ref[idx] <- r[[column]]
      selected <- seq.int(match(p, sort(qs)), count, by = length(qs))
      vf <- unlist(lapply(rows[selected], "[[", "minutes"), use.names = FALSE)
      stopifnot(length(vf) == length(ref))
      if (!is.null(observe)) observe(setting, p, vf, ref, n)
      score(sample, setting, p, vf, ref, n)
    }))
  }
  rbind(run("single", 29400L, 1L, 1L, 50L),
        run("window", 50400L, 3L, 3L, c(90L, 10L, 50L)),
        run("walk", 29400L, 1L, 1L, 50L))
}

if (sys.nframe() == 0L) {
  write.csv(rbind(compare("poa"), compare("spo")), row.names = FALSE)
}
