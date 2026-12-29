# EYadTscAt v0.18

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

## Image jobs with colibri

    ./scripts/image-test.sh        # network path only, stub engine, no model

For real pictures, build colibri's image engine on each worker
(`make qwenimage` in `sakmt/engines/colibri/c`), run
`coli serve --model DIR --port 8000` with a text-to-image model directory, and
start the worker with `--engine 127.0.0.1:8000 --allow image`. Then:

    $N image prompts.txt pictures NET --worker W1_ID --worker W2_ID --size 512x512

One PNG per prompt line. Sides 256 to 768 in steps of 32, `--steps` 2 to 50.
Replicas must return identical bytes, so use matching hardware and software, or
`--replicas 1` for devices you trust. **Not tested with a real image model.**
A worker serves one engine: do not mix text and image workers in one job.

## One model over several of your devices

`scripts/split-model.sh` runs colibri's expert cluster (GLM, GLM-5.3, DeepSeek
V4.1 only). colibri's own link has no encryption or password, so the script puts
it inside an EYabT tunnel (`eyad-net tunnel-serve` / `tunnel-open`): each side
accepts only the other's node ID, and the raw worker listens on 127.0.0.1 only
(`patches/colibri-cluster-bind.patch`). Run the script with no arguments for the
steps. Helpers still see parts of the computation, so use only devices you trust.

## Renting device resources

    ./scripts/rent-test.sh         # three owners, one renter, all here

Owner: add to the worker command

    --rent 0.002                   # TER per work unit (default 0, free)
    --allow primes,render          # which work you accept
    --for-hours 8                  # stop renting after this long
    --threads 4 --cpu 50 --max-temp 80

Renter:

    $N wallet wallet.csv --add 100                        # test credit
    $N market NET --worker W1_ID --worker W2_ID           # who offers what
    $N primes 5000000 NET --worker W1_ID --worker W2_ID \
       --wallet wallet.csv --budget 5 --max-price 0.01
    $N wallet wallet.csv                                  # balance, owed per device

One unit is: 10,000 numbers (primes), 1,000 pixels (render), one allowed token
(AI), or 10,000 pixel-steps (images). The size comes from the task, not from
the device's clock. Each verified task is paid to each device that returned the
accepted result, at the price offered before the job started. The job is refused
if its worst case is over the budget; the dearest devices are dropped first.

That is renting without a hub: the renter keeps the wallet, so owners have to
trust the renter.

## The rental hub

    ./scripts/hub-test.sh          # hub, three owners, a renter, all here

One operator runs the hub. It keeps the accounts, runs every job and verifies
it, so owners trust the hub and renters need no device IDs.

    # operator
    $N id --key hub.key                                    # HUB_ID
    $N operator book.csv --approve DEVICE_ID               # who may earn
    $N operator book.csv --credit RENTER_ID --amount 100   # test credit
    $N hub --book book.csv NET_WITH_hub.key
    # owner
    $N worker NET --coordinator HUB_ID --announce --rent 0.002
    # renter
    $N balance NET --hub HUB_ID
    $N primes 5000000 NET --hub HUB_ID --budget 5 --max-price 0.01

`render`, `ai` and `image` take `--hub` the same way. Accounts are EYabT node
IDs, so there are no passwords; keep each key file safe. Sending the same job
again returns the stored results at no charge, until your next job.

An approved device that announces while a job is running joins it, if its price
is within the renter's limit and the worst-case cost still fits the balance and
budget. This also replaces a device that dropped out.

Jobs are saved in `book.csv.jobs/`: a restarted hub finishes the running job
and does not charge twice. Those files hold prompts and results in plain form.

Limits: TER is test credit with no cash-out and no transfer. The hub runs one
job at a time. A job's description must fit in 32 KB. The operator
must be trusted, and the account book is a plain file: back it up. Renters run
only the built-in task types, never their own programs. With `--replicas 1` you
pay for results nobody checked.

## Live dashboard

    ./scripts/demo.sh              # hub, five devices, jobs in a loop

Open `http://127.0.0.1:8088/` (`WEB=` picks another port). To watch your own
hub add `--dashboard 127.0.0.1:8088` to the `hub` command. The page shows the
devices, which of them agreed on each part, what each is owed, and a render job
filling in. It only reads, has no password, so it listens on this machine only.
It never shows prompts or AI answers.

## The short way

    eyad-net server --address THIS_IP:7000       # operator; prints an invite code
    eyad-net join CODE --rent 0.002              # device owner
    eyad-net primes 5000000 --code CODE          # renter

Put `eyabt-cli` beside `eyad-net`. Keys go in `~/.eyadtscat` (or `EYAD_HOME`).
The code holds no secret: a device earns only after `operator --approve`, and a
renter needs credit. `./scripts/invite-test.sh` runs all of it. See
`../docs/PROGRAMS_AR.md`.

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

- Tested with Sakmt itself using a tiny random-weight model, not a real one.
- Two workers agree only if they run the same model and give identical text.
  Different hardware may differ slightly; `--replicas 1` skips the check.

## Limits

- A worker trusts one coordinator ID and runs built-in tasks only.
- Long chunks are fine up to 25 minutes each.
- No memory limit yet.
- Two colluding workers can still agree on a wrong answer.
- Tested as separate processes on one machine, not across real devices.
- The old plain-TCP mode (`eyad`, in `src/main.rs`) stays for local testing;
  it is not encrypted.
