# Recipe `turbo2`

Why the v1 voice engine is configured the way it is, and the measurements behind it. The
values themselves are in [`models/manifests/turbo2.toml`](../../manifests/turbo2.toml) and
[`third_party/crispasr/PIN.toml`](../../../third_party/crispasr/PIN.toml).

## Engine settings and why

- **2 decoder steps.** The Turbo S3Gen is a 2-step "meanflow" decoder. With the V3 T3 it
  is 4-5x cheaper in CPU than best1 (V3 T3 + spliced `s-v3voc` S3Gen, 6 steps), with equal
  speaker similarity and intelligibility in English and Hindi and 0.4-0.5 dB lower HNR.
- **6 threads.** On the 2P+8E i7-1255U more threads only burn CPU (4, 6, 8 and 12 were
  measured).
- **Seed 0.** The CLI re-seeds T3 and S3Gen from `--seed`, so output is a pure function of
  (binary, models, reference, text, seed). Another seed is a different rendition.
- **`CRISPASR_S3GEN_FASTCONV=0`.** `1` is faster in the vocoder but peaked at 1.094 GB on
  this recipe, too close to the budget.
- **`-sl` (reference language).** Cross-lingual cloning (an English reference speaking
  Hindi) runs T3 without guidance: better likeness and half the T3 cost.
- **Chunk caps.** Time to first audio grows with the first chunk, so the first sentence is
  alone. Peak RSS grows with a chunk's audio length, and the caps keep every measured chunk
  under the budget at the slowest speaking rates seen (see [Budget](#budget)).
- **Warm `--server` process.** Saves the model load and the reference encode (about 6 s
  idle, 15 s or more under load) on every chunk. Output is bit-identical to the CLI.
- **`--no-punctuation` on the server.** Otherwise the server downloads an unpinned
  punctuation model that TTS does not use.
- **`MALLOC_ARENA_MAX=1`, `MALLOC_TRIM_THRESHOLD_=0`, `MALLOC_MMAP_THRESHOLD_=65536`.**
  With glibc's defaults a warm engine's RSS crept about 22 MB per request and never came
  back (1.41 GB after 15 chunks). With these it levels off at the largest chunk served.

## Budget

The budget is a peak RSS per engine process, in the unit the measurements used (`ru_maxrss`
in KiB divided by 1e6).

Peak RSS follows a chunk's audio length. For English it is about 0.86 GB plus 0.037 GB per
second, measured cold with the malloc settings and the owner's enrolled 14.6 s reference
(references of 12 s and 27 s fall on the same line), so it crosses 1.1 GB at about 6.5 s
of audio. The flow decoder at Q8_0 adds a constant 32 MB to every peak; with the published
Q4_K file the line starts at 0.83 GB. Hindi and Hinglish (cross-lingual, unguided T3) sit
about 30 MB lower on the same slope and cross 1.1 GB at about 7.4 s.

Neither a word cap nor a character cap bounds the audio exactly, because the model's pace
varies with the text:

| Text | Seconds per character | Seconds per word |
|---|---|---|
| English words, ordinary to long | 0.056-0.080 | |
| English letter names ("ay bee see") | 0.095 | |
| English short-word lists ("yes, no, maybe") | | up to 0.45 |
| Hindi, Hinglish, formal Hindi | 0.069-0.102 | up to 0.51 |
| Hindi: comma lists of long English words | up to 0.123 | |
| Hindi: digits, read as Hindi number words | about 0.48 per digit | |
| Hindi: acronyms, spelled | about 0.26 per letter | |

English text is put in spoken form before it is chunked, so its caps count what the
engine says. Hindi text reaches the engine as written, so a Hindi digit or acronym letter
is weighted as several characters against the cap.

Under the earlier, looser caps (English 15 words, Hindi 14 words and 200 characters) jobs
failed with `memory_budget_exceeded`: 14 Hinglish words of long English
terms (165 characters) peaked at 1.299 GB, 14 Hinglish words (117 characters) at 1.152 GB,
14 formal Hindi words (107 characters) at 1.106 GB and a 70-character Hindi sentence with
four numbers at 1.278 GB. The published Q4_K file went over on the first two and on another
formal Hindi chunk too. The caps were therefore tightened to about 6.8 s of audio at the slowest rates
measured.

Through vcd at these caps, each job opening with a short first sentence, the worst chunk of
each kind peaked at (cold engine / warm engine):

| Text | Chunks | Worst chunk peak |
|---|---|---|
| English: the 19-long-word sentence that used to fail | 4 | 1.070 / 1.074 GB |
| English: a 19-word comma list of short words | 3 | 1.073 / 1.078 GB |
| English: long words with commas | 3 | 1.042 / 1.054 GB |
| English: comma lists of long words (85-character chunks) | 6 | 1.076 / 1.080 GB |
| English: twelve acronyms (letter names) | 5 | 1.018 / 1.027 GB |
| English: the alphabet as letters | 5 | 1.023 / 1.030 GB |
| English: money, counts, a range and a year | 4 | 1.047 / 1.059 GB |
| Hindi: four 14-18-word sentences | 9 | 1.017 / 1.030 GB |
| Hinglish sentences | 5 | 1.008 / 1.017 GB |
| Hinglish with long English terms (two texts) | 7 | 1.015 / 1.021 GB |
| Hinglish comma lists of long English words (two texts) | 7 and 4 | 1.038 / 1.042 GB |
| formal Hindi | 6 | 1.045 / 1.051 GB |
| Hindi with numbers (prices, years, counts) | 6 | 1.061 / 1.067 GB |
| Hindi with seven acronyms | 5 | 1.012 / 1.016 GB |

A warm engine's peak after a chunk is at most about the cold peak of that chunk or its own
earlier peak, whichever is higher, plus a few MB. The restart headroom restarts it
before any chunk once its peak is within 0.1 GB of the budget.

### macOS (Apple Silicon)

The same recipe runs on the macOS arm64 release, with a larger limit (`[budget.macos]` in the
manifest). The Metal path holds extra F16 buffers and the glibc `MALLOC_*` settings do
nothing there. Measured on an
M-series MacBook (warm engine, English, seed 0): a 3.6 s chunk 1.203 GB, a 2.8 s chunk
1.215 GB, a 6.4 s chunk (19 words) 1.223 GB. With the Linux budget every chunk would
fail, hence the larger one. macOS has no parent-death signal, so an engine outlives a `vcd` that is killed
outright (`kill -9`); a normal stop (SIGTERM, Ctrl-C) stops it, and so does
`scripts/voice-clone-service stop`.

## Measured levers

Owner voice, 10 English explainer sentences with numbers and acronyms, local whisper
large-v3-turbo word error rate (WER) and UTMOS predicted naturalness (1-5); the
previous Kokoro narrator scored 0.0 % / 4.52. Full tables are in the PR that added
spoken-form normalization.

| Lever | WER | UTMOS | Verdict |
|---|---|---|---|
| this recipe, text as written | 7.5 % | 3.70 | acronyms and numbers garbled |
| spoken-form normalization (shipped) | 1.4 % | 3.73 | the clarity fix |
| T3 Q8 / F16, S3Gen Q8 / F16 | 0.0-0.7 % | 3.73-3.95 | first-sentence peak 1.11-1.75 GB: over the Linux 1.1 GB budget |
| S3Gen flow decoder only at Q8 (spliced) | 0 % (6 sentences) | +0.26 | +32 MB of peak RSS; shipped, with the chunk caps above |
| 4 decoder steps | 1.4 % | 3.84 | small gain, slower |
| CFG 0.3/0.7, exaggeration 0.3/0.7, temperature 0.6 | 0.7-2.1 % | 3.70-3.78 | noise |
| reference EQ or output EQ (+6 dB shelf) | 1.4 % | 3.71-3.80 | brighter, slightly less like the speaker |
| rate 1.2 / 1.5 (WSOLA) | 0.7 / 1.4 % | 3.56 / 3.35 | intelligibility holds; a little naturalness lost |
| best of 4 seeds per sentence | - | +0.20 | 4x the compute; needs a scorer vcd does not have |

## Not covered yet

- A real-engine golden test (exact PCM hash per CPU class, HNR floor, RSS ceiling) as an
  automated tier.
- A baked voice-conditioning pack, so a restarted engine skips the reference encode
  (the only baker for this model is upstream's Python/torch), and a GPU build.
