# Use the standalone command

Check the archive against the trusted digest for the correct operating
system and CPU. Keep the executable, notices and example together.
Use a writable directory and a fresh graph name.

In the extracted ZIP on macOS or Linux, run

```sh
./viafold build example/input demo.viafold
./viafold stream demo.viafold < example/transfer.ndjson
```

On Windows use the two Command Prompt lines in the packaged `README.txt`.
The first two records have `minutes` of `[15, 35]` and `[null, null]`.
The matrix must end with `{"type":"end","rows":2}`. The following route
records should reach the destination at 30,601 service seconds. The
reverse search should start at 28,738 seconds.

For local inputs use the [same directory layout](local-data.md).
Replace the example paths and send one [JSON request](https://github.com/ToniFdezG/viafold/blob/main/docs/protocol.md#matrix)
per line through the same stream. A terminal error invalidates partial
results. A null value in a complete row means no trip under the request
limits. Use a separate graph or private directory for a new build.
