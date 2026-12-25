# The 1.0 fixture corpus

Real project files written by **Applause 1.0**. They are the compatibility gate
for `applause-model`'s importer, and they are **frozen**.

## Do not regenerate these

A fixture that is regenerated from the current code tests nothing: it will agree
with whatever the code now believes, including the day the code becomes wrong.
The value of these files is precisely that they cannot change under the importer.

They were written once, by 1.0's own serializer. 1.0 is no longer in the tree,
so these files are also the only surviving description of its format.

If a fixture legitimately needs to change, that is a format decision: say so in
the commit message, and expect `tests/import_corpus.rs` to need updating with it.

## What each one is for

| File | Ver | Covers |
|---|---|---|
| `empty.json` | 5 | A default project. Must import to `Document::default()`. |
| `song.json` | 5 | Everything: tempo automation + a meter change, all three track kinds, routing/sends/VCA, an instrument with a 300-byte opaque state chunk, an fx chain with params/bypass/side-chain, MIDI clips and notes, an audio clip with fades/warp/reverse, comping in *both* kinds, three flavours of automation lane, markers, CC bindings, mixer scenes. |
| `pre-processor-ids.json` | 3 | Plugins addressed **positionally** (`PluginParam { slot: Fx(1) }`, no plugin `id`s), plus an orphaned CC binding whose track was removed. Exercises the pre-v4 migration, where an off-by-one silently automates the wrong plugin. |
| `bare-curve-lane.json` | 2 | An automation lane as a single bare `curve`, from before automation had clips. Exercises the fold into one full-width clip. |

The last two are **forged**: 1.0 stopped writing those shapes before it reached
v5, so they were made by downgrading v5 output — the same inverse 1.0's own
migration tests used. Everything else is 1.0's serializer output verbatim.

`song.json` names audio under `audio/` that is not checked in. That is
deliberate: it is the "project restored without its audio" case, and
`import_corpus.rs` uses it to pin what a save does with a path it cannot
resolve. The one test that needs real audio stages its own stub files.

## Adding a fixture

Add the file, add its name to `CORPUS` in `tests/import_corpus.rs`, and write
what it must import to — by hand, read off the JSON. `the_corpus_is_fully_covered`
fails otherwise, because a fixture nothing asserts about is decoration.
