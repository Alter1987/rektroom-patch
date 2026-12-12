# RektRoom game patch

A Rust rewrite of RektRoom's game patch for **Rec Room client 20260323.14**, ported from the
MIT-licensed [`recflare/patch-2026`](https://github.com/recflare/patch-2026) (© 2026 dukedotdev).
It points the game at RektRoom's servers and restores the features the official backend used to
drive. The original game files are left untouched; the patch loads at launch and is never written
into the install.

It is its own thing: every default address is under `rektroom.dev`, and it carries no RecFlare
address or key.

## What's in the box

The release zip `2026Patch-<tag>-x64.zip` holds five drop-in files that sit next to `RecRoom.exe`:

| File | What it is |
| --- | --- |
| `2026patch.dll` | the patch (built as `rektroom_patch.dll`, shipped under this name) |
| `Injector.exe` | loads the patch into the game at launch |
| `2026patch.ini` | settings, set up for RektRoom |
| `RecRoomScreen.bat` / `RecRoomVR.bat` | start the injector then the game, in desktop or VR mode |

The RektRoom launcher installs and updates these for players; this repo is where they're built.

## Layout

- `crates/patch-core` — everything that doesn't touch the game, tested on its own:
  settings (`2026patch.ini`), the address rewriting that sends the game to RektRoom, the voice-key
  check, the supported-client fingerprints, and the small shared data structures.
- `injector` — `Injector.exe`: checks the folder and settings, prepares the client's retired
  anti-tamper service, and loads the DLL. Only ever attaches to the `RecRoom.exe` in its own folder.
- `dll` — `2026patch.dll`: the injected library. Hooks the game through the vendored
  [MinHook](dll/minhook) (BSD-2-Clause). A small C shim (`dll/shim/seh.c`) gives the hooks a
  structured-exception guard, so a bad game pointer falls back to the original instead of crashing,
  as the original C++ does.

## What the patch does

**Points the game at RektRoom.** It rewrites the discovery host `ns.rec.net` to RektRoom's
(`ApiHost`), moves cached addresses to the service domain (`ServerDomain`), scopes the certificate
compatibility check to that domain, and imports the voice server's public key (`VoiceKeyXml`). All
of this comes from `2026patch.ini`; blank values leave the client's own.

**Fixes what the retired backend broke.** The stored-device-ID mismatch that hung launch and Create
Account (`SuppressDuidMismatch`), the anti-tamper module-scan exit, a circuits lifecycle crash, and
a player-property type read.

**Restores backend-driven features.** Friend requests, the friend import and the handshake-gesture
friend add; local-test presence for Maker Room and Studio; Roomie no-credit activities; screen-share
capture (via Windows, since the client ships an unsupported stub) and target framerate; spawner
previews; optionally accepting unsigned images; and test-case cache invalidation.

## Settings

`2026patch.ini` has a note beside every option. It ships set up for RektRoom
(`ApiHost=https://ns.rektroom.dev`, `ServerDomain=rektroom.dev`); the launcher keeps those current
and fills in RektRoom's public `VoiceKeyXml`. `VoiceKeyXml` accepts only a public RSA key (Modulus
and Exponent); a private key is refused here and never belongs in this process — it stays on the
voice server. For testing, `REKTROOM_TACHYON_PUBLIC_KEY` can name a file whose contents replace
`VoiceKeyXml`.

## Building

Needs the MSVC x64 C++ build tools (for MinHook and the SEH shim) and a stable Rust toolchain.

```
cargo test --workspace
python tools/release.py            # build and stage the five files in dist/staging
python tools/release.py v0.1.0     # also write 2026Patch-v0.1.0-x64.zip
```

CI builds and tests on every push and, on a `vX.Y.Z` tag, publishes the zip as a release — the
same drop-in set the launcher downloads.

## Scope and safety

- Addresses, offsets and instruction bytes are all for client **20260323.14**. Three modules must
  match their fingerprints before any hook is installed (checked by the injector on disk and again
  by the DLL once loaded); one changed file and the patch does nothing.
- The patch never overrides the room transport address; the room/voice endpoint always comes from
  matchmaking. A supplied key applies to that endpoint.
- DXGI desktop duplication (the fast capture path, and the only one for HDR monitors) isn't ported
  yet; screen capture falls back to GDI, which works on every monitor. See
  [`dll/src/capture/duplication.rs`](dll/src/capture/duplication.rs).
- The DLL's hooks can only be verified against the real client; `patch-core` and the injector's
  checks are covered by tests.

## License

MIT, like the upstream it's ported from. See [`LICENSE`](LICENSE); the upstream notice is kept in
[`LICENSE.upstream`](LICENSE.upstream), and MinHook's in [`dll/minhook`](dll/minhook).
