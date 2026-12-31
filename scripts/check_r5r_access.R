# Verify one map annotation at a time in the public example, without editing it.
# Run from the checkout with the same arguments as compare_r5r.R.
source("scripts/compare_r5r.R")

directions <- function() {
  sample <- "poa"
  data <- system.file("extdata", sample, package = "r5r", mustWork = TRUE)
  scratch <- tempfile()
  on.exit(unlink(scratch, recursive = TRUE))
  status <- system2("uv", c("run", "--python", "3.13", "--no-project", "--no-build",
                            "--with", "osmium==4.4.0", "python", "-IB",
                            "scripts/check_r5r_access.py", shQuote(cli),
                            shQuote(data), shQuote(scratch)))
  stopifnot(status == 0L)
  # Hold the paired source vectors only in this process. Compare whole minutes
  # and the positions of all unreachable cells before printing any totals.
  originals <- new.env(parent = emptyenv())
  changes <- c("single-50" = 504L, "window-10" = 1103L, "window-50" = 1132L,
               "window-90" = 1140L, "walk-50" = 0L)
  for (variant in c("original", "roundtrip", "explicit", "368222624")) {
    map <- if (variant == "original") file.path(data, "poa_osm.pbf") else
      file.path(scratch, paste0(variant, ".osm.pbf"))
    seen <- character()
    collect <- function(setting, p, vf, ref, n) {
      key <- paste(setting, p, sep = "-")
      stopifnot(n == 1227L, key %in% names(changes), !(key %in% seen))
      seen <<- c(seen, key)
      if (variant == "original") {
        originals[[key]] <- list(vf = vf, ref = ref)
        if (key == "single-50") {
          at <- c(10L * n + 23L, 22L * n + 11L)
          stopifnot(is.na(vf[at[1]]), vf[at[2]] == 43L, all(ref[at] == 43L))
        }
      }
      before <- originals[[key]]
      stopifnot(identical(ref, before$ref))
      if (variant == "368222624") {
        stopifnot(identical(vf, before$ref))
        diff <- sum(xor(is.na(vf), is.na(before$vf))) +
          sum(vf != before$vf, na.rm = TRUE)
        stopifnot(diff == changes[[key]])
      } else {
        stopifnot(identical(vf, before$vf))
      }
    }
    result <- compare(sample, streets = map, observe = collect)
    stopifnot(setequal(seen, names(changes)))
    cat(variant, nrow(result), "complete panels checked\n")
    invisible(gc())
  }
  cat(sum(changes), "differences in the transit panels. Walking answers unchanged.\n")
}

directions()
