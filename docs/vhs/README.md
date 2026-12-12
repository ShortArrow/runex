# VHS Demo

This directory contains a `vhs` tape for recording the `runex` CLI demo GIF.

## Record with Docker (recommended)

```bash
bash docs/vhs/record.sh
```

Builds a Docker image with Rust + VHS, compiles runex inside the container, and outputs `docs/vhs/demo.gif`. Only Docker is required.

## Record manually

The tape writes to `/out/demo.gif`, a directory that exists only inside the container. To record with your own `vhs` and `runex`, first change the tape's `Output` line to a path on your machine, such as `docs/vhs/demo.gif`, then run:

```bash
vhs docs/vhs/demo.tape
```

Do not commit the changed `Output` line; `record.sh` relies on `/out`.
