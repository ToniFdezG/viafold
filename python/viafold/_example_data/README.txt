Viafold | First travel-time matrix

Use these synthetic data offline. For the standalone command, start in
the extracted directory. Choose a new graph path in a writable folder.

On macOS and Linux

    ./viafold build example/input demo.viafold
    ./viafold stream demo.viafold < example/transfer.ndjson

On Windows in Command Prompt

    viafold.exe build example\input demo.viafold
    viafold.exe stream demo.viafold < example\transfer.ndjson

The stream starts with two matrix rows for 15 July 2026. Minutes to
Transfer and Bravo are [15, 35] at 07:55 and [null, null] at 08:00.
The walk to the first stop takes time. Starting at 08:00 misses the
first bus. A null means there is no trip within the limits.

After the matrix end record, both journeys reach Bravo at 08:30:01.
The second searches backwards from that deadline. The latest start
is 07:58:58. Points use longitude before latitude. Query clocks use
seconds since the start of the service day.

With the Python package, viafold.example_network() builds the same
network in a temporary directory. See the installation guide for
working with your own local data.

https://github.com/ToniFdezG/viafold/blob/main/docs/installation.md
