# Mods

The plan, and the part of it that exists. **No mod features are built yet**: there is no installer, no enable/disable
switch and no browser. What exists is the layer every future feature has to go through, so that nothing else in the app
has to know mods are a thing.

## Where mods go

```
Android/media/dev.rerbr.android/
  rbr/                 the installed game — never written to by a mod
  rbr-mods/<name>/     one folder per mod, read over the install
  settings.txt
  saves/
```

A mod is a folder under `rbr-mods/`. It is read *over* the install, never into it: a mod that crashes, is half copied
or holds junk cannot damage what was installed, and deleting the folder removes the mod completely. The content layer
finds the install first and the mods after it, and a file in a mod wins over the same path in the install.

A folder in `rbr-mods/` that holds none of the files below is skipped rather than reported as broken: a folder of
screenshots is not a mod.

## What a mod may contain

The formats are the game's own; nothing new is invented for mods.

| Path | What it is | Read by |
| --- | --- | --- |
| `Cars/Cars.ini` + `Cars/<car>/` | the car list and the cars it names | `rbr-formats` INI parsing, the same code the install goes through |
| `Maps/Tracks.ini` + `Maps/<track>/` | the stage list and the stages it names | the same |
| `physics.rbz` | the physics archive, including NGP — the same file the base game has | `rbr-formats` / the physics crate, unchanged |
| `Maps/<track>/…` | a stage's own files, overriding the install's | the content layer's `find` |

NGP physics is a mod in the same sense as anything else: the car's physics comes from the archive the content layer
resolves, so an NGP pack dropped into `rbr-mods/` is read through exactly the same path as the base game's physics.
Nothing in the code names a specific car, stage or physics file.

## Limits

`content::Limits` travels with the content and applies to the install and to every mod alike:

* `max_texture` — the largest texture on a side. 4096 by default, which is what the A04e's PowerVR adapter reports;
  `Limits::for_adapter` lowers it when a GPU says less and never raises it above 4096. A texture past it is a hard
  failure in wgpu, so content is checked against this rather than discovered by crashing.
* `max_texture_memory` — 512 MB of texture memory for all content together.
* `max_files` — 200,000 files per root, a guard against a folder of junk.

## Errors

* The install missing files is reported by `game::check`, and the start screen shows what is missing and keeps Start
  game disabled. A mod is never required.
* A mod folder that is not content is skipped silently.
* A file that is not found is `None`, not an error: callers decide whether they can go on without it.
* Nothing here panics on a bad path; the status line and the log carry the readable reason.

## Not built, and untested

* No installer, no enable/disable, no ordering beyond alphabetical, no conflict report, no uninstall.
* Per-mod limits (a mod can use the whole budget today), hashes and verification.
* **No mod has been loaded on a phone.** The layer is tested on the host only (`content::tests`): discovery, override
  order, case-insensitive paths, a missing mods folder, and the limits.
