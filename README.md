# Applause

A GPLv3 DAW prototype. Mostly just a playground for testing new workflows and
GUI ideas. Undergoing major changes, but it's technically working today.
Highlights:
* Support for the 3 major cross-platform plugin formats (including GUI!)
* Has a piano roll, timeline and mixer
* Several projects at once, in tabs or side by side
* Works out the song's chords and key, and shows them as you write
* A drum machine with a drum roll, for one track or many
* Sheet music, for a clip or the whole song
* A visualiser for what each track and each plugin adds
* A browser that plays samples, MIDI and projects before you open them
* A SoundFont player
* Automation clips
* Audio and MIDI recording
* Sidechain routing
* Free zoom on the mixer and timeline
* The world's most average suite of built-in effects

**[Try it in your browser](https://madadog.github.io/Applause/)**, or run it with
`cargo run --release -p applause-studio`

Focus areas for now:
* Midi music/EDM: Load plugins, click in some tunes and beats, get a song out.
* Live recordings: Hit an instrument and talk at a mic, do a couple takes and
edit 'til your heart's content.
* Both: Record vocals over an audio/midi track.

The core idea is to daily drive this program until I've hit and resolved most
of the edge cases. Hopefully I'll end up with something I'm happy with, if I
don't, then whatever. Contributions welcome, feel free to hack on it and make
it work for your use case. Make a pull request and I'll accept it if the idea's
well-founded. In particular: Windows and Mac support.

Here's what the assistant has to say about it:

Applause is a stack of crates: a document model and a realtime engine that
know nothing about each other, a headless DAW (`applause-session`) that
assembles them with devices and plugin hosting, an edit layer that owns
selection and every registered action, and frontends on top. The egui GUI
(`applause-studio`) is the main one; a command-line tool and a terminal
tracker share the same session. [`ARCHITECTURE.md`](ARCHITECTURE.md) is the
map, and [`FEATURE_OVERVIEW.md`](FEATURE_OVERVIEW.md) lists what the GUI can
do, how you reach each thing, and the known gaps.

```sh
cargo run --release -p applause-studio               # the GUI (binary: studio)
cargo run --release -p applause-studio -- --demo     # …opened on a demo project
cargo run -p applause-cli -- render song.applause -o song.wav
cargo run -p applause-tracker                        # the terminal tracker
cargo test --workspace                               # no hardware needed
./test.py                                            # the tests your changes touch, without the slow ones
```

[`test.py`](test.py) runs the tests in parts: `./test.py sizes piano` by name,
`--affected` all that the changes since `main` touch, `--failed` what failed last
time, `--all` everything. Several programs go at once, and those that measure time
go by themselves. The whole takes long only for the sweeps of `applause-dsp`, which
play every sound of every instrument; a change above it does not need them.

Linux only for now, or [a browser](#in-a-browser). Plugin hosting covers CLAP, VST3 and LV2, each behind a
cargo feature of `applause-hosts` that the GUI turns on. Screen-reader support
is a feature the GUI leaves off (`--features screen-reader`), because the
D-Bus stack under it is a sixth of a release build.

To build it you need a C toolchain, `pkg-config`, and the development files
for ALSA, JACK and lilv; the snapshot tests also want Mesa's software Vulkan
driver, so that no graphics card is part of the pictures. On Debian or Ubuntu:

```sh
sudo apt install gcc libc6-dev pkg-config libasound2-dev libjack-jackd2-dev liblilv-dev
sudo apt install mesa-vulkan-drivers                 # for `cargo test`
```

That list is what a stock Ubuntu 24.04 container needed before `cargo test
--workspace` passed, and nothing else on the machine matters to the tests: no
soundcard, display, plugins or network, and nothing of Applause's is read from
or left in your home directory. `Cargo.lock` is checked in, so everybody builds
the same dependencies. On 64-bit ARM the LV2 binding does not compile yet; build the GUI
with `--no-default-features --features clap,vst3`.

## In a browser

<https://madadog.github.io/Applause/> is the same program without plugin
hosting, built from `main` by [`pages.yml`](.github/workflows/pages.yml) each
time something is merged. To build it yourself you need rustup and
[Emscripten](https://emscripten.org), at the versions
[`web/build.sh`](web/build.sh) names, and none of the libraries above:

```sh
web/build.sh                # into target/page; QUICK=1 in front to try a change
web/serve.py                # and look at it on http://localhost:8000
```

## Releases

A release is one archive for 64-bit PCs, on the repository's Releases page: the
GUI (`studio`), the command line (`applause`) and the tracker (`tracker`). They
run on Ubuntu 24.04, Debian 13, Fedora 40 and what is newer, and need ALSA and
lilv, and JACK or PipeWire's stand-in for it if you want either:

```sh
sudo apt install libasound2t64 liblilv-0-0
tar -xzf applause-0.1.0-x86_64-linux.tar.gz && ./applause-0.1.0-x86_64-linux/studio
```

`add-to-menu.sh` in there puts it in the desktop's menu and makes it what opens
a `.applause` file, for you alone; `--remove` undoes that.

To make one, set `version` in `Cargo.toml`, commit it with the `Cargo.lock` that
follows from it, and push a tag of the same name:

```sh
git tag v0.1.0 && git push origin v0.1.0
```

[`release.yml`](.github/workflows/release.yml) builds and publishes it, with
notes GitHub writes from what was merged; a tag with a hyphen in it
(`v0.2.0-rc.1`) is a pre-release. [`packaging/release.sh`](packaging/release.sh)
builds the same archive on your own machine. Neither runs the tests: that is
yours to do before you tag.

## Workspace

| Crate | Role |
|---|---|
| `applause-studio` | the egui GUI: arrangement, piano roll, automation, mixer, routing matrix, plugin rack and editors |
| `applause-cli` | `applause render / inspect / diff / plugins` |
| `applause-tracker` | a terminal step sequencer |
| `applause-edit` | selection, focus, clipboard, snap; the action registry, keymap and palette |
| `applause-session` | the headless DAW: document + engine + devices + live plugins |
| `applause-model` | the document: commands, undo, the `.applause` package, the 1.0 importer |
| `applause-engine` | the realtime engine: a compiled program swapped into a running graph |
| `applause-time`, `-midi`, `-music`, `-audio-file`, `-stretch`, `-plugin`, `-dsp`, `-hosts`, `-scan`, `-rt`, `-io` | DAW-agnostic foundation crates, MIT OR Apache-2.0 |
| `applause-boundaries` | the layering rules, as tests |

## License

Applause is free software under the GNU General Public License, version 3 or
any later one: [`LICENSE`](LICENSE). The foundation crates are MIT OR Apache-2.0
instead; each crate's `Cargo.toml` says which it is.

What came from elsewhere keeps its own license:

- The music signs in the sheet-music view are a small subset of Steinberg's
  Bravura, renamed and used under the SIL Open Font License
  ([`notation-OFL.txt`](crates/studio/assets/notation-OFL.txt)).
- How English words are said is from the CMU Pronouncing Dictionary
  ([`CMUDICT-LICENSE`](crates/speech/data/CMUDICT-LICENSE)), and the numbers of
  the old speech chips from MAME
  ([`MAME-LICENSE`](crates/dsp/src/speech/MAME-LICENSE)).
- Reading voices made for Flite and hts_engine was written after both
  ([`FLITE-LICENSE`](crates/voices/src/ahead/FLITE-LICENSE),
  [`HTS-LICENSE`](crates/voices/src/ahead/HTS-LICENSE)).
