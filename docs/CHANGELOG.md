# Changelog

## v0.8.0 (in progress)

- **Version 0.8.0**, as OpenMTM2.
- **FM109's train stays on its bridge** (user report): a 4x4 Evolution train rides the solid scenery under it, the
  bridge's deck, not only the terrain (docs/OPENMTM2_BUGS.md).
- **The gear strip** (the G view's gauges) draws in the in-game font while it is chosen (user report).
- **Merged** och-dx's camera controls with a separate rear-view mirror binding (#4) and cockpit gauges lit with the
  headlights (#6).
- **POD.INI only**: the game mounts what its POD.INI lists and nothing else; `--pod` stays a test switch. The free
  pack is an optional download from OMC's web page with its own POD.INI.
- **The install check reads files, not archive names** (omc-rules `mounts::REQUIRED_ROLES`): a POD.INI is complete when
  its archives hold, whatever they are called or however they are merged, the startup files (`DATA\SUN.TXT`,
  `MODELS\GARAGE.BIN`), the sounds (`SOUND\ACCEL3B` as WAV, OGG or MP3), the cockpit (`DATA\POWERBIG.480`,
  `ART\FI480.RAW`) and the trucks (a `TRUCK\*.TRK`, `MODELS\AXLE3.BIN`). The POD manager and Kpodman lite keep an
  archive that holds the last copy of one of them, and say which.
- **Dropped files** go to the POD manager (not during a race or in Setup); it links mtm2.com's tracks and trucks.
- **Russo One** is the in-game font (settings version 17, OpenMTM2's presets): every bitmap-font text, the loading
  screen's too, draws in it while it is on or when the archives hold no bitmap font. The classic presets keep the
  bitmap fonts.
- **MTM2's own songs** that community tracks name play OMC's stand-ins when no archive has them.
- **About** credits everyone whose work the free pack is made from; GOLD mode's fast step takes Shift.
- **Options during a race**: what can do nothing in a race is greyed out ("Not while a race is on": Hall of Fame,
  Instant Replay, Start screen, About, Load race, POD manager, POD.INI, imports); what takes effect when a race is
  built says "(from the next race)" (physics, detail, texture size, track lighting, waterfalls, Evo grass, the
  computer trucks, the presets, the Extensions tab).
- **The EVO camera system names the Hood first**, as 4x42.exe numbers it (a view slot takes modes 0 to 6: Hood,
  Cockpit, Window, Inertia, Sky Cam, Chase Near, Chase Far; the pause menu's handler at `0x45bdfe`). A vehicle without
  a Hood goes without it, and the system still starts in the Inertia view.
- **Track ambience** (OpenMTM2 0.8.0, `src/game/ambience.js`; track format version 6 "Ambience"): a track's .TXV may
  give its own sky, haze and light (`skyTopColor`, `skyBottomColor`, `skyHorizon`, `skyImage`, `fogColor`,
  `fogStartFt`, `fogEndFt`, `lightTint`, read by OpenPhotex `read_txv_ambience`). In Clear weather its sky (a 256 x 256
  gradient, with the picture over the bottom 160 rows, its top quarter fading out) takes the level's place, also after
  a weather change back to Clear, and its haze takes the clear day's, scaled to the same range
  (`min(7000, drawDistance * 0.97)`). Its light tint colours the sun, the light with no direction and the classic
  look's unlit ground in every weather. omc-rules `ambience`, omc-assets `track::load_sky` and `weather_sky`,
  omc-render `fog::track_fog` and `light_rig::tint_light` (view.wgsl `tint`).
- **Tilted camera-facing cards** (OpenMTM2 0.8.0, track-build.js `tilt`, track-scene.js `tiltedParts`): a type 8 or 9
  box (or a CPR tree) keeps its pitch and roll built into its geometry; the turn to the camera is about the upright and
  replaces only its heading. Placements tilted differently are drawn as separate batches, animated ones too.
- **No sun shadow on camera-facing cards** (OpenMTM2 0.8.0, render/sun-shadows.js): types 8 and 9, CPR's trees and
  4x4 Evolution's far cards take no sun shadow, which their own shadow, cast held square to the sun, would lay down the
  card's middle.
