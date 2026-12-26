# EYadTscAt v0.10

A coordinator splits a job, workers compute the chunks, and a chunk is accepted
only when `--replicas` (default 2) different workers return the same bytes.
The network is EYabT: end-to-end encrypted, every node has its own identity.

## Quick test

    ./scripts/local-test.sh      # builds, runs a whole job here, prints PASS

## Two devices

Put `eyabt` and `eyadtscat` side by side on both (Linux or macOS, with Rust),
on the same network, then follow the three commands at the top of
`scripts/two-devices.sh`. Each step prints the next command to copy.

A worker that loses the bridge keeps trying to reconnect (up to every 15s);
The coordinator reconnects too and hands out the unfinished chunks again; it
gives up after 3 minutes without the bridge. `./scripts/reconnect-test.sh`
checks both. If the coordinator itself is killed, run it again with the same
`--journal` file.

## AI jobs with Sakmt

    ./scripts/ai-test.sh model.gguf        # builds ../sakmt, runs a real job

The worker's `--engine` can be Sakmt's `sk_serve` or the bundled colibri
(`coli serve`, set `COLI_API_KEY`). Every worker needs the same model and the
same engine options, or their answers differ and nothing is accepted. Slow
generations are fine: the worker answers "still working" every 30 seconds and the
coordinator keeps waiting, for up to 25 minutes per prompt (20 per engine call).

## One model over several of your devices

`scripts/split-model.sh` runs colibri's expert cluster (GLM, GLM-5.3, DeepSeek
V4.1 only). The main device is then one ordinary EYadTscAt worker. That link has
no encryption or password, so it is for your own private network only, never for
strangers' devices on the EYadTscAt network.

## Layout

    projects/
      eyabt/        your EYabT source (unchanged)
      eyadtscat/    this project: core (std only) and net/ (EYabT layer)

## Build (needs Rust)

    cd eyabt     && cargo build --release -p eyabt-cli
    cd eyadtscat/net && cargo build --release

## Run

In `eyadtscat/net`. `N=./target/release/eyad-net`, `C=../../eyabt/target/release/eyabt-cli`.

    $C id --identity-file bridge.key          # BRIDGE_ID
    $N id --key co.key                        # CO_ID   (coordinator)
    $N id --key w1.key                        # W1_ID   (run on device 1)
    $N id --key w2.key                        # W2_ID   (run on device 2)

    # coordinator machine
    $C relay --enable --identity-file bridge.key --local-listen 0.0.0.0:7001
    # each worker device
    $N worker --key w1.key --connect IP:7001 --bridge BRIDGE_ID --coordinator CO_ID
    # coordinator machine, another terminal
    $N primes 5000000 --key co.key --connect 127.0.0.1:7001 --bridge BRIDGE_ID \
       --worker W1_ID --worker W2_ID

Also `render out.bmp` and `ai prompts.txt` (one prompt per line).

## Saving progress (coordinator)

Add `--journal job.journal`. If the coordinator stops, run the same command
again and only unverified chunks are redone. A journal from a different job is
refused. It holds results in plain form: keep it private, and delete it when
the job is done.

## Who did verified work

Add `--ledger ledger.csv` to a job, then `eyad-net report ledger.csv`. It counts
chunks per worker ID that matched or did not match the accepted result. It is a
work count only, with no value, and anyone who can edit the file can change it.

## Wrong results

A result is accepted only when `replicas` workers agree. On primes and render
jobs, a worker that is outvoted 3 times gets no more work in that job and its
unconfirmed results are thrown away. AI jobs do not count strikes, because
honest machines can produce different text. This does not stop workers that
cheat together, and the ban does not carry over to the next job.

## Owner controls (worker)

    --threads 4      cores to use (default 1)
    --cpu 50         percent of each core's time (default 100)
    --max-temp 80    pause at this temperature, resume 5 degrees lower (Linux)

While it runs, type `pause`, `resume` or `quit` (or Ctrl-C).
A pause takes effect within a moment for CPU tasks. An AI request already sent
to the engine finishes first, and `--cpu` does not limit the engine.

## AI with Sakmt

Start `sk_serve` on the worker device, then add `--engine 127.0.0.1:PORT` to the
worker (key from `SAKMT_API_KEY`). The worker calls
`POST /v1/chat/completions` with temperature 0.

- Tested against a fake engine only, not against Sakmt itself.
- Two workers agree only if they run the same model and give identical text.
  Different hardware may differ slightly; `--replicas 1` skips the check.

## Limits

- A worker trusts one coordinator ID and runs built-in tasks only.
- One chunk must finish within about 50 to 60 seconds.
- No memory limit yet.
- Two colluding workers can still agree on a wrong answer.
- Tested as separate processes on one machine, not across real devices.
- The old plain-TCP mode (`eyad`, in `src/main.rs`) stays for local testing;
  it is not encrypted.
