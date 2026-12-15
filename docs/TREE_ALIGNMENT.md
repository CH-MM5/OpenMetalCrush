# Tree and scenery alignment

A personal OpenMetalCrush addition for MTM2 tracks. It is off the upstream path: every
hook into existing files is a single call, guarded by the setting below, and all logic
lives in its own modules. Turning the setting off leaves the original scenery transforms
alone.

## Setting

**Options -> Advanced -> OMTM2 -> Snap trees to hitboxes** is on by default. Turning it
off leaves the original track transforms, collision boxes, driving physics and track
files unchanged. No replacement POD is needed, and the change is visual only.

## Tree snapping

- `omc-assets/src/tree_snap.rs` indexes static, upright, unnamed type 0 trunk candidates
  in a wrapping grid.
- It checks flat, stationary type 8 facing models with a single textured mesh. Model and
  texture names have no effect. It samples 64 points per row and takes the median opaque
  count of three rows near the base. At least two of twelve higher rows must show gaps
  and at least 1.5 times that count. This admits broad cacti while rejecting solid signs.
  Dense canopies can be missed and unusual props can pass.
- The center must be within 5 ft horizontally and the two bases within 5 ft vertically.
  Multiple candidates or competing placements are skipped. Exact duplicates may share a
  box. Only the draw matrix's X and Z change.
- Type 9 models have their own collision behavior and do not use this matching step.
- The pass only runs for MTM2 tracks and only when the setting is on.

## Facing scenery centering

- `openmetalcrush/src/billboard_center.rs` examines each facing draw once at scene
  assembly. The mapped alpha mask determines the median horizontal center per row.
- The estimate uses the strip 5-10% above the bottom, or the lowest 5% when the upper
  strip spans more than twice the lower width. The shift applies to local X before the
  camera-facing turn, including animation frames.
- The source mesh and other instances that do not face the camera keep their original
  coordinates. The algorithm assumes rectangular texture mapping. Low foliage, broad
  roots, unusual UV layouts and non-tree props can give imperfect estimates.

## Checking in game

Load Farm Road 29, type `GOLD` during a race and press **Ctrl+B** to cycle the collision
overlay through wireframe, solid and off. Compare the same tree from opposite sides. With
**Snap trees to hitboxes** off, the overlay should match the original placement. Turn it
on in Advanced -> OMTM2 and reload the track: the wireframe stays fixed while the drawn
tree and its facing card line up with the trunk box.
