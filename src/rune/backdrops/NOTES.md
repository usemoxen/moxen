# Moxen Rune Backdrops — Capability Spike & Scene Notes

## Capability Spike (Step 1)

Verified on **Apple M5** (macOS) against pinned Rune revision `c56b9816` under both Rune's default native Metal backend (`metal-backend`) and `RUNE_GPU_BACKEND=wgpu`, via executable GPU tests in `tests/capability_spike.rs`:

| Capability | Result | Evidence (`tests/capability_spike.rs`) |
| --- | --- | --- |
| **(a) Multi-pass HDR (`Rgba16Float`), half-res bloom, temporal ping-pong, ACES tonemap, `El::effect` composite** | **PASS** (Metal + wgpu) | `spike_a_multipass_hdr_bloom_temporal_and_timestamps`: center `[255, 252, 226, 255]`, corner `[0, 0, 0, 255]` |
| **GPU pass timing (`wgpu::Features::TIMESTAMP_QUERY`)** | **PASS** (Metal + wgpu) | `ts_supported=true`, measured ~24 µs (native Metal) / ~18 µs (wgpu) for the 3-pass spike |
| **(b) Sampled textures with mipmaps (`mip_level_count: 4`) and trilinear filtering** | **PASS** (Metal + wgpu) | `spike_b_mipmapped_sampled_textures`: mip 0 reads `[255, 0, 0, 255]`, mip 2 reads `[0, 0, 255, 255]` |
| **(c) Compute shaders writing storage buffers + `Rgba16Float` storage textures** | **PASS** (Metal + wgpu) | `spike_c_compute_storage_buffer_and_storage_texture`: compute writes particles + `texture_storage_2d<rgba16float, write>`, render pass reads both on same encoder (`[25, 217, 166, 255]`) |
| **(d) Indexed mesh + vertex buffer + per-instance buffer + `Depth32Float` depth test** | **PASS** (Metal + wgpu) | `spike_d_mesh_vertex_instanced_and_depth`: front green instance (`z=0.2`) occludes back red instance (`z=0.8`) -> `[0, 255, 0, 255]` |
| **(e) `NativeSurface` / `IOSurface` route** | **WORKS, NOT NEEDED** | `spike_e_native_surface_import` passes; macOS `PixelBuffer::from_iosurface` requires `unsafe` + CoreVideo/IOSurface + 8-bit BGRA/NV12 only, whereas `Compositor` already gives direct same-device `Rgba16Float` access with `#![forbid(unsafe_code)]` |

### Limits & Quirks Noted in Rune `c56b9816`

- Rune's native Metal backend (`crates/rune-gpu/src/metal/`) implements compute, storage buffers/textures, `Rgba16Float`, `Depth32Float`, mipmapped textures, instancing, and `TIMESTAMP_QUERY`, while deliberately omitting binding arrays, >4 MRT color attachments, render bundles, `Queue::write_buffer_with`, occlusion queries, and non-WGSL shaders. None of those omissions restrict our backdrop renderer.
- Rune's vendored `wgpu` API uses `Option<VertexBufferLayout>`, `Option<bool>` / `Option<CompareFunction>` in `DepthStencilState`, and `Result<BufferView, MapRangeError>` from `BufferSlice::get_mapped_range()`.
- `Frame::srgb_blend()` indicates whether the final UI render target expects sRGB-encoded premultiplied output (`true`) or linear premultiplied output (`false`). Our final composite pass converts accordingly and applies blue-noise / triangular dithering against 8-bit banding.
- The native macOS host stops invoking `Compositor::render` when the window is hidden/occluded; clamping `dt` to `0.0..=0.05` prevents time catch-up jumps on resume.

## Architecture Decision (Step 2)

**Chosen route:** Direct Rune `Compositor<S>` + `El::effect` slot inside `moxen-backdrops` (`#![forbid(unsafe_code)]`), owning:

1. **Catalog (`catalog.rs`)**: `SceneId` (all 13 models + sub-variants) and `scene_for_model(&str) -> SceneId` matching the TUI's `src/tui/ui/scenes/catalog.ts` family-word rules.
2. **Backdrop Engine (`engine.rs`, `compositor.rs`)**:
   - Shared procedural GPU textures built once per `DeviceKey`: tileable multi-octave value/Perlin+Worley FBM noise texture with mipmaps, 64×64 blue-noise / IGN dither texture, and shared bloom pyramid (`Rgba16Float` HDR scene buffer + half/quarter/eighth-res dual-filter Kawase bloom chain + ACES Filmic tonemapping + dithered final composite into Rune's `Renderer::draw_with`).
   - GPU-side 1.1 s smoothstepped model-to-model camera/crossfade transition: renders outgoing and incoming scenes (or blends directly in the transition pass) with Opus↔other zoom/pan camera travel.
   - Reduced-motion (`reduced_motion` / `--scene still`): renders one deterministic still frame at `STILL_POSE` and sets `animating = false`.
   - Frame pacing & adaptive quality: caps live animation at 60 fps and drops to 30 fps after pointer idle (`IDLE_SECONDS = 3.0`), offers explicit `Quality::High | Standard | Low` tiers (Low disables bloom, compute, and cuts octaves/particles), and measures real GPU time via `TIMESTAMP_QUERY` + CPU p50/p99 to step down automatically if frames exceed the 4 ms budget.
   - Upgrade path: ship clean, high-craft fragment+instanced GPU versions of all 13 scenes first, then upgrade hero scenes (`Opus`, `Sol`, `Haiku`, `Luna`, `Astra`, ...) with compute simulations, 3D/instanced geometry, and HDR bloom.

## Assets & Licenses

- Zero network calls at runtime.
- Zero third-party art files; all textures (noise, blue noise, star fields, LUTs, flow fields) are procedurally generated at startup on CPU/GPU.

## Scene Notes & Benchmarks

### 1. Opus (`opus`) — Spiral Galaxy
- **Identity**: Grand two-arm logarithmic spiral galaxy in the upper right, domain-warped plum/indigo/clay nebula, differential-rotation dark dust lanes, 8-spike Claude diffraction nucleus, twinkling multi-temperature starfield + 4-point hero stars, periodic twin-tail comet (`--variant comet`), subtle pointer gravitational lens + star brightening.
- **Techniques**: `Rgba16Float` HDR sky pass sampling the procedural mipmapped noise texture + instanced Gaussian/Airy star pass (3,200 High / 2,000 Standard / 700 Low) + 4-level Dual-Kawase bloom + ACES Filmic tonemap + blue-noise TPDF dithering + reading-column legibility scrim.
- **Visual revision**: v1 suffered `pow(negative, 2.8)` NaN black dots along the spiral trough and an over-exposed core from stars piling at `r ≈ 0` + heavy marble warping. v2 clamped all `pow` bases, hollowed the inner star radius (`r >= 0.065`), softened nebula mip sampling (`lod 1.6..2.2`), and tuned bloom threshold `0.85` / strength `0.28` so the 8-spike spark and spiral dust lanes read cleanly in both dark and light themes.
- **Measured perf** (Apple M5, 1440×900@2x Standard): CPU p50 ~0.31 ms / p99 ~0.42 ms; GPU ~1.0–2.2 ms.
- **Planned upgrade**: Compute-driven star & dust-cloud simulation with higher particle count and pointer gravitational velocity kick.

### 2. Sonnet (`sonnet`) — Fourteen Reciting Strings
- **Identity**: Fourteen silk light-strings colored by Shakespearean rhyme scheme (`ABAB CDCD EFEF GG`) twisting along the bottom edge and rising up the right flank. Recites one line every 2.6 s with 10 iambic-pentameter syllable pearls lighting left-to-right (stressed beats brighter), sympathetic rhyme-partner pluck waves, golden closing couplet *volta*, drifting rim-lit lens bokeh, and pointer fingertip deflection/strumming.
- **Techniques**: Analytical perpendicular-distance SDF filaments in `Rgba16Float` HDR with ribbon-band vertical early-out (skips ~80% of off-ribbon pixels), Dual-Kawase bloom, soft crossover saturation compression so all 14 hues stay distinct at pinch points, and watercolor-ink blending in light theme.
- **Visual revision**: v1 crossed slightly behind `Done 2h` in the Recent list and had sharper bokeh rings. v2 lowered the ribbon curve slightly (`0.955 - 0.24 u³`), softened bokeh falloff, and added crossover saturation compression.
- **Measured perf** (Apple M5, 1440×900@2x Standard): CPU p50 ~0.34 ms / p99 ~0.47 ms.

### 3. Sol (`sol`) — Close-Orbit Sun
- **Identity**: Giant Sun cresting the bottom-right corner with 3D sphere-projected boiling granulation, physical limb darkening, rotating sunspots (umbra + penumbra), bright magnetic faculae, thin chromosphere rim, silky radial coronal streamers, arched magnetic plasma prominence loops (with periodic and `--variant eruption` CME lift), outward solar wind, deep-space stars far from the glare, and a tiny sunward-lit ocean planet with glowing cyan bow shock under the pointer.
- **Techniques**: Spherical projection onto procedural multi-scale Worley granulation (`noise_tex.g`) and FBM, stretched polar-coordinate coronal rays, analytic dipole prominence arches, and linear-calibrated solar blackbody hues feeding Dual-Kawase bloom.
- **Visual revision**: v1 had pale lemon photosphere colors (unconverted sRGB constants in linear HDR), blotchy wide-spread solar wind dust across the dark canvas, and slightly wavy prominence arches. v2 applied `srgb_to_linear` to the fiery tangerine/amber/crimson palette, tightened radial coronal streamers, smoothed prominence arches, and tucked the Sun slightly deeper into the bottom-right corner for clean Recent-list readability.
- **Measured perf** (Apple M5, 1440×900@2x Standard): CPU p50 ~0.34 ms / p99 ~0.42 ms; cold single-frame GPU 2.08 ms.
- **Planned upgrade**: Compute-simulated 3D solar-wind particle stream interacting dynamically with the pointer planet's magnetosphere.

### 4. Haiku (`haiku`) — Lacquer Branch & Autumn Pond
- **Identity**: Black lacquer with maki-e gold ink (dark) / sumi-e on washi paper (light). A single curved calligraphic branch reaches from the top-right with dry-brush *kasure* texture; a still pond along the bottom reflects the branch with refracted ripples from Bashō's unseen frog splashes (*kireji*); seasonal *kigo* supports autumn maple leaves (default), spring sakura petals, summer bioluminescent fireflies, and winter snow; a vermillion hanko chop sits at the right shoreline; pointer creates pond ripples or nudges falling leaves.
- **Techniques**: Analytic curved-arc calligraphic branch SDF with procedural dry-brush noise, perspective-foreshortened elliptical ripple wave solver with refracted reflection sampling, rotated leaf-and-midrib SDF, and HDR bloom on summer fireflies.
- **Visual revision**: v1 used straight stick segments with abrupt angles, thick pond rings, and a visible halo cutoff on summer fireflies. v2 replaced segments with smooth parabolically bowed arcs at organic acute branching angles, narrowed ripple rings (`2.0 pt`) for delicate silver speculars, and widened firefly halo falloff (`52 pt`) with smooth fade.
- **Measured perf** (Apple M5, 1440×900@2x Standard): CPU p50 ~0.34 ms / p99 ~0.48 ms; GPU 1.18 ms.
- **Planned upgrade**: Compute-simulated 2D shallow-water heightfield (`Rgba16Float` ping-pong) for persistent interactive ripples and real refracted reflections.

### 5. Fable (`fable`) — Illuminated Specimen Drawer
- **Identity**: Warm museum entomological specimen drawer (dark velvet/wood in dark theme, archival cream botanical plate in light theme) with subtle grain, engraved right-margin rule, and 22 instanced 3D-flapping butterflies and hawk moths across all 7 species (Graphium teal panes, Red-banded scarlet, Sulphur, Small Blue, Checkered swallowtail, Peach Glasswing, Olive/Rose Hawk Moth) cycling between free flight and settled pinned display, with pointer repulsion for butterflies and lamp attraction for moths.
- **Techniques**: Warm gallery background pass + instanced quad pass (`scenes/lepidoptera.rs`) evaluating tapered forewings, scalloped swallowtail hindwings, curved antennae, botanical venation, iridescence, and drop shadows.
- **Visual revision**: v1 wings looked slightly round and small. v2 sculpted sharper upward-swept forewings, scalloped hindwings, delicate curved antennae, boosted specimen scale ~1.35×, and enriched the warm gallery spotlight.
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU 0.54 ms (dark) / 0.58 ms (light).

### 6. Mythos (`mythos`) — Bioluminescent Nocturnal Moths
- **Identity**: Fable's unpinned nocturnal twin: midnight indigo-violet mist, shimmering constellation threads connecting neighbouring moths on the right flank, all 6 mythic nocturnal species (Luna with long tails, Atlas with pale windows, Death's-head with thorax skull mark, Emperor with staring eyespots, Rosy Maple, Ghost) wrapped in HDR bioluminescent halos, subtle drifting scale-dust, and a warm golden pointer lantern drawing every moth toward the light.
- **Techniques**: Background mist + constellation-thread SDF pass + additive HDR instanced moth pass (`scenes/lepidoptera.rs`) feeding Dual-Kawase bloom; pastel-ink specimens in light theme.
- **Visual revision**: v1 pointer lantern had a visible radial cutoff at 220 pt and slightly heavy constellation lines. v2 added smoothstep radial falloff (`240 -> 28 pt`), thinned constellation threads, and added edge-feathered bioluminescent scale-dust.

### 7. Astra (`astra`) — Interstellar Warp Voyage
- **Identity**: "Per aspera ad astra" 36 s voyage loop (`--variant cruise|jump|arrive` or live loop): 3D perspective starfield flying toward the camera, turning sapphire hyperspace tunnel, Doppler blue-shifted streaking stars during jump, azure drop-out flash, and destination star / sweeping twin-beam pulsar with horizontal cool cyan anamorphic cinema flare; pointer steers the vanishing point and banks the flight.
- **Techniques**: Log-polar hyperspace tunnel + anamorphic flare/pulsar sky pass + instanced 3D perspective warp-streak pass (`scenes/astra.rs`, 1,800 High / 1,200 Standard / 450 Low quads aligned dynamically along each star's 3D radial velocity segment).
- **Visual revision**: v1 hyperspace tunnel looked slightly cloud-like/dense around the vortex. v2 stretched the log-polar radial coordinates (`log_r * 0.22`), softened mip LOD (`1.9`), lowered tunnel opacity (`0.28`), and boosted light-theme cobalt streak visibility.
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU 0.83–0.92 ms.

### 8. Terra (`terra`) — Apollo Earthrise
- **Identity**: Earthrise seen from lunar orbit: a scrolling cratered grey lunar horizon along the bottom with a 3D raycast Earth hanging in the upper right featuring deep sapphire oceans with specular sun-glint, multi-biome continents (forests, desert belts, polar ice), drifting trade-wind clouds with soft shadows, Rayleigh atmospheric limb scatter, golden coastal city lights, and a subtle polar aurora on the night hemisphere; pointer acts as the Sun swinging daylight around both Earth and the lunar craters.
- **Techniques**: Single-pass raycast 3D sphere + procedural mipmapped continent/cloud/city layers + distance-LOD perspective lunar regolith with analytical craters + HDR bloom on atmospheric limb and city lights.
- **Visual revision**: v1 had high-frequency perspective moiré on the lunar surface, an overly crimson terminator band, and busy small continents. v2 introduced distance-scaled mip LOD (`1.2..4.8`) plus analytical lunar craters, broadened continental/cloud scales, and softened twilight scattering (`0.028`).
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU 1.19–1.31 ms.

### 9. Luna (`luna`) — Moon Over Night Earth & Aurora Ribbons
- **Identity**: Terra turned around: a curving night-side Earth horizon along the bottom glittering with golden cities under a thin blue Rayleigh atmosphere and green 557.7 nm airglow; 5 layered 3D-folded aurora curtain ribbons dancing above the horizon in emerald-green -> teal -> violet emission; above in the upper right hangs the 3D Moon with 11 authentic near-side maria (Procellarum, Imbrium, Serenitatis, Tranquillitatis, Crisium…), Tycho & Copernicus ejecta rays, cool blue-silver earthshine (`--variant crescent` / `--variant aurora`), and pointer-driven phases.
- **Techniques**: Raycast 3D Moon + night-Earth sky pass + real instanced triangle-strip aurora curtain ribbon meshes (`scenes/luna.rs`, 96 segments × up to 5 layers) with viewing-angle fold thickening (`18 / (dx + 6)`) and Dual-Kawase HDR bloom.
- **Visual revision**: v1 light-theme aurora ribbons were too pale and the night Earth horizon was slightly heavy-navy. v2 lifted light-theme Earth to a calm twilight slate-blue and raised light-theme watercolor aurora opacity so both themes balance cleanly.
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU ~1.56 ms.

### 10. Hydrogen (`hydrogen`) — Balmer H II Emission Nebula
- **Identity**: Star-forming H II emission nebula glowing in Hydrogen's real Balmer spectral lines — H-alpha crimson-rose (656 nm), H-beta turquoise-cyan (486 nm), and H-gamma violet-indigo (434 nm) — sculpted by dark molecular-dust pillars with backlit UV ionization rims around an upper-right O-star nursery, twinkling newborn stars, 5 unclipped diffraction-spiked hero stars, and a pointer-placed hot O-type star locally ionizing surrounding hydrogen gas.
- **Techniques**: 3-octave mipmapped volumetric FBM emission clouds, directional backlit dust-pillar gradient (`dust_here - dust_toward_cavity`), HDR Dual-Kawase bloom on O-stars and ionization fronts, and rose/turquoise watercolor washes in light theme.
- **Visual revision**: v1 had contour-line marbling across the entire screen; v2 replaced contour lines with directional backlit UV ionization rims and tightened the nebula to the upper-right leaving the reading column calm; v3 fixed cell-boundary clipping on the 4-point diffraction hero stars by placing 5 unclipped nursery hero O-stars.
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU 2.6–3.0 ms.

### 11. Neon (`neon`) — Noble-Gas Plasma Discharge & Obsidian Reflections
- **Identity**: High-voltage noble-gas discharge (585–640 nm) in a midnight-cobalt obsidian darkroom: three interlocking 3D-projected precessing neon orbital rings (640 nm vermilion, electric crimson-magenta, 585 nm amber) with counter-rotating plasma striations around a pulsing cathode core, braided plasma filaments on the left flank, liquid-glass rippled obsidian floor reflections across the bottom, and forked capacitive high-voltage plasma arcs leaping from the cathode to the pointer.
- **Techniques**: Gradient-normalized ellipse SDFs with 3D front/back depth weighting, moving discharge beads & orbiting packets, mirrored noise-rippled floor evaluation (`eval_neon_scene`), HDR Dual-Kawase bloom on incandescent plasma cores, and vivid scarlet/magenta graphic ink mode in light theme.
- **Visual revision**: v1 ambient darkroom haze spread slightly wide across the center column, the mirrored floor reflection barely caught the bottom of the 3 rings, and light-theme plasma cores washed slightly pale. v2 tightened the cobalt/magenta ambient envelope, increased floor vertical reflection reach (`3.35x`) so all three interlocking rings shimmer cleanly across the obsidian floor, and gave light-theme cores crisp crimson ink contrast.
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU 2.52–2.88 ms.

### 12. Argon (`argon`) — Noble-Gas Plasma Globe
- **Identity**: Serene noble-gas blue-violet plasma globe (415–420 nm violet `#854DFF`, periwinkle `#4794FF`, orchid `#C757FA`, incandescent white-lavender core) suspended in the upper-right inside a thin blown-glass containment sphere. A central metallic Tesla electrode radiates 10 sinuous branching plasma tendrils that flatten into glowing lilac-orchid corona kisses against the inner glass wall, while the pointer acts as an electrostatic palm touch bending nearby tendrils and igniting a luminous capacitive bloom.
- **Techniques**: Analytic polar/projected multi-harmonic plasma tendrils with procedural noise sway and secondary forks, inner-wall flattened corona kisses, Fresnel blown-glass shell with curved specular crescent and opposite internal bounce glint, and HDR Dual-Kawase bloom.
- **Visual revision**: v1 had a faint outer halo cutoff at `rn=1.18`, a round dot catchlight, and a slightly heavy uniform glass rim. v2 widened the outer halo fade cleanly to `rn=1.45` (keeping the 10-tendril loop strictly guarded inside `rn<1.04` for fast GPU time), sculpted a realistic curved upper-left glass specular crescent + lower-right bounce glint, flattened the orchid corona kisses along the inner glass circumference, and modulated the thin glass rim by light direction and corona proximity.
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU ~2.3–2.9 ms.

### 13. Carbon (`carbon`) — Graphene Honeycomb Lattice & Ray-Traced Diamond
- **Identity**: Architectural sp² graphene honeycomb lattice spanning the canvas in quiet gunmetal-graphite (silver-slate in light) with slow sweeping diagonal caustic beams and a pointer pinpoint inspection light catching bond edges and carbon vertices in silver-white and spectral diamond dispersion. In the upper-right floats a slowly rotating 3D brilliant-cut diamond crystal with knife-sharp bevels, transparent refracted interior facets, vivid sapphire/emerald/topaz/ruby internal Cauchy fire, and razor-sleek external prismatic dispersion rays.
- **Techniques**: Analytic hexagonal graphene SDF (edges + atom vertices + calm reading-column vignette) + exact 3D ray-convex-polyhedron intersection against a 17-facet brilliant-cut diamond (flat table, 8 crown bezels, 8 offset pavilion facets), Schlick diamond Fresnel (`F0=0.172`), separate R/G/B refracted internal pavilion bounces, dual front/back 3D facet-edge detection for transparent internal bevel geometry, and HDR Dual-Kawase bloom.
- **Visual revision**: v1's diamond looked slightly milky-silver in dark and matte-gray in light because tight R/G/B IOR spacing muted internal fire, and external rays were slightly thick. v2 added refracted exit-face internal bevel lines, widened artistic Cauchy dispersion (`2.16 / 2.42 / 2.74`) for vivid sapphire/topaz/ruby/emerald facet flashes, tightened external prism rays (`28x`), and softened center reading-column graphene caustics.
- **Measured perf** (Apple M5, 1440×900@2x Standard): GPU ~4.3–4.4 ms.










