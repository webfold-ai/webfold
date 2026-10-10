# Wave6 final source cut

This is the current cut after an alphabetical module-order formatting repair.
The earlier [candidate cut and failed gate](../README.md) remain preserved.
Source set: `45df311ddd549c3e446ff0b59f8ed137faf430305f41c803f3673c330e4a3be3`
(93 adapter-project members). The release adapter remains byte-identical to the
candidate, SHA-256 `2189521493ee2c4be8c3678bde75df311927f21f88a56071a907da8fded354f5`.

The frozen replay retains 47 original empty outputs, all 1,000 acquisition
outcomes and 1,388 zero-exit paired converter calls. No newly empty or newly
nonempty static result appears. Full output comparison finds 501 changed
Webfold outputs from wave4; comparator outputs and all stderr stay identical.
All 211 fixture assertions and 785 Webfold source checkpoints pass.
The fresh policy track retains 70 observations, 350 zero-exit converter calls,
three acquisition failures and no independent accuracy score. Explicit options
are separate diagnostic arms; default benchmark policy stays unchanged.
The strict zero-empty gate exits 1 at47; six tracker corruption controls reject
faults. The aggregate check and 126-control suite are pending for this source.
