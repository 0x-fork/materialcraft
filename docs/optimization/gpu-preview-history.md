# MaterialCraft GPU preview and cache history

Use this record when changing graph execution, FX-Maps, preview ownership, automation,
device lifetime or material storage. It collects observations from the native GPU work
through 12 December 2026. Preserve the observed failure cases even when the implementation
changes. Append a dated result when a finding changes, with the old and new revisions,
the workload, the evidence and the reason. Keep the original result available.

[Before and after PR 418](gpu-preview-replay.md#before-and-after-pr-418-12-december-2026) · [Replay and measurements](gpu-preview-replay.md) · [Control protocol](../control-protocol.md) ·
[Earlier resize and export reference](brick-resize.md) ·
[Earlier Windows library, export and GPU study](windows.md)

## How we got here

| Stage | Observation and decision | What a later change can break |
| --- | --- | --- |
| Resident filters and 2D handoff, `f7b28531` | Read the base blur plane in place. Pass device images through graph instances and draw resident 2D images on the presentation device. Check actual channel precision before reuse. | A display path can move pixels back to the host for zoom, sampling, screenshots or export. Check each caller. |
| GPU integration, `e3ef4a48`, [PR 418](https://github.com/storytold/materialcraft/pull/418) | Ported the GPU work onto MaterialCraft `66008fcf` with craft-libs `9a911790`. Covered FX-Map traversal and rasterization, image-reading functions, blends, warps and additional filters. | A GPU badge can conceal host work. Record graph calls, GPU operations inside instances, transfer directions and host preparation separately. |
| 4K recovery | A ten-second wait disabled the shared device. Bricks showed wrong colors at 4K, followed by 13 FX-Map errors back at 2K. Bound queued work in batches of roughly 256 MiB and scope waits to submissions. | An expired wait must leave subsequent valid work possible. Preserve real device loss as an error. Re-run a second edit after a failed or cancelled one. |
| Same-size seed change, `6b48f477` | Successful resizing still left a 21.64 s seed change with 30,689 MiB in use across the adapter. The published graph held old full images during the next cook. Release stale device-only intermediates on seed and size changes. | Weak history references alone cannot release a strongly owned plane. Protect selected ports, material sources, output nodes and mixed outputs. |
| Nested graphs, `06c1ef37`, accounting, `8cb7c92c` | Release nested results after their last active reader. Count distinct published planes. Bricks still retained 135 planes and 9.02 GiB at 4K in its main preview. | A graph-local reuse table, progress message or recovery closure can extend a buffer lifetime past its last consumer. |
| Selective retention, `6c952c0a` | Separate card images from full-resolution results. A repeated opacity edit initially reran 100 of 144 nodes because publishing the active document replaced its own dependency entry. Ignoring only an unreferenced self-copy reduced this to 8. | A real linked instance still needs invalidation. Test both a new self-copy and a changed library, plus undo, a replaced wire and a new connection. |
| Budgeted editor, `34de3e00` | Rank optional images by avoided work per byte. Reuse private GPU buffers and upload packed inputs without expanding all samples to floats. | Test both abundant memory and forced eviction. A fast cache hit is useless if it carries stale pixels or displaces required working storage. |
| Node coverage and program reuse, `6816b03d` to `59eb5416` | Moved more normalized blends, blur paths, transforms, Distance, scaled gradients and resource compositing to the device. Shared immutable function code, FX-Map traversal templates and pixel pipelines across cooks. The Bricks 4K Warp median fell from 2,418 to 477 ms. Blend rose from 63 to 76 ms. | [Replay the same edits](gpu-preview-replay.md#node-coverage-and-program-reuse-12-december-2026). Check nested host image work and changed output sets. Keep slower edits and cache misses in the record. |
| Interactive 3D default, `d5df1a42` | New editor views skip mesh displacement unless a saved view requests it. Explicitly enable it to reproduce the earlier measurements. | A saved default must survive reopening. The 4K run without displacement had a zero cache allowance before a slow opacity edit. Measure cache state before blaming the view. |

## Ownership and the last reader

1. Trace the real owner before changing a limit. The `session.resources` history budget
   covers CPU data. History holds weak references to live device results. The editor,
   material preview, outstanding submissions, upload reuse, queues and driver can each
   keep separate allocations alive. A 2048 MiB history limit cannot enforce a VRAM limit.
2. Count active incoming edges after switch pruning. A parallel reader finishes when its
   result is published under the scheduler lock. Starting its job cannot release inputs.
   Keep the outputs requested by a nested caller. Drop both the node result's full plane
   and the local reuse entry when the last eligible consumer finishes.
3. Full material channels, selection and the 2D target take priority. Cards use GPU
   RGBA8 pictures up to 96 × 96. Preserve original size, kind, output port and result key.
   A card may satisfy display reuse only. Reconstruct full pixels from the matching
   immutable document and sampling state. Check revision and cancellation at publication.
4. On an edit, walk backwards from changed or requested results to unchanged full
   ancestors. Reuse untouched cards. Compare authored parameters, bindings, functions,
   seed, size, input images and dependency identity. Moves and labels alone should leave
   the working set intact. Invalidate conservatively for ambiguous graphs or changed context.
5. Check every alias. The viewport can still own an encoder awaiting submission. Only
   recycle private scratch after its last read has been submitted to the same queue.
   The blur and gray filter pool holds at most two buffers matched by exact size within
   16 MiB per device. A published output never enters this pool.

Relevant code lives in [reader accounting](../../crates/eval/src/readers.rs),
[document comparison](../../crates/eval/src/preview_delta.rs),
[card replay](../../crates/eval/src/editor_preview.rs),
[editor publication](../../crates/ui-egui/src/cook.rs) and
[scratch ownership](../../crates/render/src/compute/scratch_planes.rs).

## Sample sweep and resolution changes

The December 12 follow-up used the 30 bundled PBR materials and the seven material
graphs in `templates.sbs`. At 2048 × 2048, the development build based on
`accbfdd9` completed seed 17 for 33 of the 37 materials without a reported
host image operation. The four others still had explicit errors. Fencing,
Fabric 009 and Paper 005 contain singular transforms. Wood American Cherry
uses an unsupported motion blur definition. The separate processing templates
are outside this count. Check errors and host operations separately. Neither
counter proves equality with the CPU reference.

A targeted retest covered all four failing materials and the failing template.
Fencing, Fabric 009 and Paper 005 now complete with 177, 489 and 612 GPU image
operations respectively and no reported host image operations. Each transform
holds one source coordinate constant. The direct output-to-input UV calculation
can sample that row or column without inverting the matrix. Keep rejecting
non-finite inputs, two constant coordinates and nearly dependent nonzero rows.

Combined coverage is 36 of 37 materials. Wood American Cherry still reports
unsupported `motionblur` at node 53 and seven host image operations. The
separate Material Composite Shadows template still lacks the `ShadedBG` source
output. The targeted retest did not repeat the successful cases.

Reproduce the memory failure with Tiles 003 in native automatic mode. Open
the material, set 2048 × 2048 and change the seed through 17, 18, 19 and 17.
Check device health, retained plane bytes and GPU operations at each step. An
earlier run exhausted device memory and continued with 996 host image operations,
excluding input and output bridges. In the follow-up, all four steps reported
1,013 GPU operations, no host images and no node errors. The repeated seed
reproduced the output means. Compare individual channels for precision work.

For Bricks 001, open the graph at seed 17. Compare 1024 × 1024 and 2048 × 2048
before making an edit. All 24 direct external instances changed size and key.
Of 26 instance output images, only one matched the smaller cook bit for bit
after reducing the larger result with the texture library's box filter. This
experiment compares one specific reduction with a procedural recook. It does
not establish interchangeability for other graphs. A mip may replace sampling
work only when the consumer actually requests that sampling operation.

At 2K the unchanged preview reused all 144 top-level results. Editing Levels
138's low output twice required 99 and 15 GPU operations, respectively,
compared with 674 for the first 2K cook. The first edit rebuilt intermediate
inputs that had only retained thumbnails. The next edit recomputed just the six
affected top-level nodes. Restoring the original setting reproduced all nine
output images bit for bit. These are work counts from a native evaluation probe
with selective preview retention, not latency benchmarks or timing assertions.

For future cache work, count a stable input only after checking resolved size,
format, seed, external revisions, graph arguments and upstream keys. A constant
size alone does not make a procedural result invariant. Keep cache storage
bounded even when retaining host mip levels. Include readback and upload
traffic in any comparison. The public [graph parameter documentation](https://experienceleague.adobe.com/en/docs/substance-3d-designer/using/substance-graphs/graph-parameters)
describes the inheritance context.

## Precision and compiled functions

Check the same seed in independent CPU and GPU cooks with empty caches.
Compare dimensions, channel kinds, errors and every stored channel bit. Include
intermediate nodes. At 256 × 256 and seed 17 the original Bricks 001 result
differed in 1,489 of 1,376,256 output channel values. Keeping separate rounding
points at the sibling moves and branch offsets of FX-Map traversal reduced this
to 133. The remaining differences came from the Normal filter, including a
nested use in ambient occlusion. Correcting square root and component division
removed the remaining differences on the test adapter. Bricks 005 and Concrete
Pavement also matched at the final outputs despite differences upstream. Check
other materials, resolutions and adapters independently.

A useful isolation test feeds CPU-generated stamp records into the GPU rasterizer.
If that matches, compare the traversal records in order before touching the raster
kernel. Check a short sequence that moves an offset forward and back. Algebraic
cancellation of those moves can change the stored center by one rounding step.

The 37 materials reach 1,992 authored dynamic parameter fields, 492 embedded
FX-Map functions, nine Pixel Processor bodies and 23 called function definitions.
These are static counts including inactive branches. Sharing immutable code
must keep per-call bindings, output types, system variables and the exact linked
body separate. In particular, changing a denominator from positive to negative
zero can change a normalized pixel even when numeric equality holds. Test both
reuse and invalidation. An automatic retry after a failed device read must resolve
the same getter name as the compiler, including a leading reference marker.

Nested filters can bind a supported scalar expression directly to a device
settings buffer. Reuse the compiled program and bind the current input values.
The current paths cover eligible Blend opacity and plain Warp intensity.
Directional Warp angle and intensity need different math. A static scan of
the expanded samples found 4,608 paired expressions within non-uniform blur.
A switch probe can already evaluate those properties before the image pass.
Count actual evaluations before assuming that moving the final arithmetic
saves that work. If a device scalar is declined, restore its property and
retry the image filter with the resident inputs.

## How the editor chooses images

The native GPU editor in both automatic and forced mode ranks inputs, bitmaps, graph instances, branches with at
least two distinct consumers and immediate inputs to selected or edited nodes. The
identity of a sample material or node never affects the decision. For Bricks, inspect
Moisture Noise, BnW Spots 2, Warp 4, Fractal Sum Base and Blend 122 as examples.

The initial heuristic estimates reconstruction time using available device timing,
otherwise measured node time or previous scheduling time for a hit. It divides shared
upstream cost among active edges and stops propagating through completed retained
inputs. Higher fan-out increases the weight logarithmically. Immediate inputs to an
edit or selection receive an extra weight for the next slider change. Divide by the
actual device plane bytes. Evict the lowest scores until the optional images fit.
The estimate depends on execution order and timing. It does not measure future edit
probability or guarantee an optimal set. Keep those assumptions visible when tuning.

Inputs one edge before a shared material output can use spare space. Follow
output and reroute aliases to find the producer. Keep this speculative set
separate from edited inputs. A trial that gave both the same weight displaced
useful images at 128 MiB. The revised policy admits a speculative plane only
when it fits, evicts it first and keeps charging its rebuild cost downstream.

In a 2K desktop comparison at seed 17, set Levels 138's low output to 0.13,
then 0.29 and restore it. With 5,907 MiB available to the optional cache,
the first edit used 15 GPU operations versus 21 before. Subsequent edits used
15 on both builds. The cache after the seed used 512 MiB versus 464 MiB.
The next edit to Blend 126 still needed 23 operations on both builds.
The separate 128 MiB probe showed no consistent improvement. The first edit
varied with eviction order. Keep adapter memory readings and the preceding
preview's budget alongside the results.

The [budget](../../crates/eval/src/preview_cache/budget.rs) reserves 768 MiB plus four
full-size RGBA32F working images. Optional graph storage gets at most one third of
remaining free space and one fifth of total memory above 3 GiB. Clamp both at zero.
These values are starting heuristics. Retained uploads and reusable scratch share
a separate allowance of one eighth of the preview budget. Check the effective
upload limit when profiling. Required images, small cards, active work and
allocator reservations have separate lifetimes.

### Regression checks from the review of #418

- Reduce free memory during a cook. Keep a plane charged until its last optional
  owner releases it. If thumbnail generation fails, skip that plane and continue
  eviction. Report the excess even when the effective budget reaches zero.
- Hold a sampled scalar after dropping the graph. In forced GPU mode the scalar
  must release the sampled texture. A captured CPU retry can keep that entire
  branch alive outside the budget.
- Change an exposed argument or caller image while keeping the document fixed.
  Compare against a fresh cook and replay a thumbnail from the previous revision.
- Display an F16 or F32 FX-Map, sample one pixel and compact the card. RGBA float
  planes use four words per pixel. Reinterpreting them as two packed words
  corrupts colors. Only the requested texel needs to cross to the host.
- Replace several 4K maps together. Drop obsolete map textures before creating
  any replacements. Save during a render and check that export retains the frame
  visible at the click while the editor continues to respond.
- Run a short blur, cancel an in-flight readback and retry on the shared device.
  Submission completion and map callback delivery can occur on different threads.

The [sampler](../../crates/render/src/compute/preview_memory.rs) runs off the UI
thread. It matches NVIDIA PCI device IDs through the system GPU utility on Windows
and Linux, and AMD device IDs through Linux sysfs. For identical adapters use the
lower reading. Missing or expired telemetry at cook start uses a conservative estimate
based on the allocator reservation and caps optional graph images at 128 MiB.
A storage binding limit cannot tell us available memory. Recheck pressure during work
and on existing editor frames. A lower budget can discard optional planes between edits.
This is a best-effort policy. Confirm actual peak residency on a 4 GiB adapter before
claiming support there.

## Paths and evidence worth preserving

- The forced GPU path drops CPU retry closures. Automatic mode preserves recovery
  through shared lazy host results with weak references to device planes. Queue
  cancellation must keep the submission fence until pending work completes. Check an unsupported operation,
  a driver error, cancellation and re-entry. Keep the CPU implementation as the
  independent output reference.
- FX-Map control, image reads and rasterization need separate route checks. Record
  ordering, seed, nested calls, input image identity, overlay order, precision and
  tiling. The host still prepares shaders and work lists. A graph instance reported
  as CPU can contain GPU filters. A dispatch count alone cannot show transfer cost.
- Packed host U8 and U16 inputs to compatible material passes use a quarter and half
  of float channel storage respectively, before word padding. Check gray, color,
  masks, odd widths, actual backing precision, normalized rounding and reuse of older
  float uploads. Blur, warp and atlas inputs can still use floats. Avoid blanket
  conversion of intermediate values to half precision.
- Small edits and seed changes answer different questions. On the earlier Bricks
  run a Warp 4 edit needed 98 evaluations after compaction versus 69 before. Its
  4K cook still fell from 2.00 s to 1.75 s. Measure elapsed time and retained bytes
  alongside hit counts. Track cold, warm and repeated edits separately.
- A low interactive resolution can change sampling, filtering and absolute-size
  subgraphs. Compare against a reference at **each** size. Verify final full-resolution
  export independently. Future tiled baking needs explicit handling of neighborhoods,
  wrap boundaries, displacement, FX-Map stamps and global reductions. No tiled editor
  execution was assumed in these observations.

## FX-Map lessons for a refactor

The [traversal generator](../../crates/nodes/src/pattern/gpu_traversal.rs) derives
stack storage from the graph. The device carries traversal state across dispatches.
Splitting a deep graph into independent roots can change the random stream, the
variables inherited by children and the order in which stamps overlap. Keep routing
visits even when they emit no shape. For streamed accumulation, preserve unsaturated
values across batches until the operation's specified conversion point.

The [device traversal](../../crates/render/src/compute/fx_map_traversal_device.rs)
uses sampled image slots and their actual formats. It still reads blocks of draw
records back to the host. Distinguish those bytes from image downloads. If the
pipeline changes, account for the original source image, function inputs, atlas,
records and raster output independently. A smaller host transfer can coexist with
higher device copy traffic. Count both.

Replay the [device tests](../../crates/render/src/compute/fx_map_device.test.rs)
for a branch reading resident image properties, a loop feeding a later property,
a deep traversal split across dispatches, overlapping branches sharing random draws
and streamed unsaturated accumulation. Include empty and rectangular images. For
shader reuse, vary constants and input identity independently of program structure.
A reusable program cannot authorize reuse of pixels from another graph revision.

## Finding remaining host work in a preview

Inspect `session.inspect` after the editor publishes a cook. Read
`previewWork.hostImageOperations` by definition, including nested graphs. A graph
instance, a disabled node or a connected output can forward a device plane without
dispatching its own shader. Counting every row marked `cpu` in the tree overstates
the cost of these bridges. Cached nodes do no new image work. Look at
`previewWork.gpuOperations`, `dispatches`, `inputUploadBytes` and `readbackBytes`
alongside the host counts. One filter can issue several dispatches.

An empty host image count does not establish zero CPU time or zero transfers.
Host graph scheduling, input decoding, shader setup, some value expressions and
FX-Map draw records still matter. Counted bytes cover the instrumented operations.
Check publication, thumbnails and display transfers separately. Test normalized
inputs and floating-point inputs independently. Keep the CPU reference for
unsupported formats, resource limits and unavailable devices.

For mixed resolutions, determine which sampler the node uses before sharing code.
A decoded linear bitmap or SVG uses continuous weights. A stored bitmap can have
multiple rounded intermediate levels. A Curve or Gradient Map can amplify a one-bit
change in a resized input into a different table tap. Test both a 2 by 2 enlargement
and a 3 to 1 box reduction across adjacent black and white stops. Include aliased
inputs, grayscale against color, transparency with hidden RGB and odd dimensions.
For Distance, compare equal-distance ties and wraparound with the same jump order.

## Parallel FX-Map iterations in Concrete 002

The partial 2K timing sweep on December 12 exposed an outlier in Concrete 002.
Tile Generator 12 places 140 by 120 shapes. Changing its column count from 14 to
140 increased the seed-17 cook by 3.29 seconds. Changing the output from 256 to
2048 pixels per side barely affected the time spent in the generator. This points
to placement count as the main cost. Individual node measurements include waits
for other GPU work and overlap, so adding them double-counts time.

Commit `84d553a5` distributes independent placements within one GPU workgroup.
This applies only to a root iteration with a single repeated leaf, no initial
child and no shared variable scopes. Each lane advances the same random sequence
by index and writes to the original record slot. Ordered compositing, bounded
readbacks and cancellation between blocks remain in place. Other graph shapes
keep the serial GPU traversal. The adapter test
`parallel_iterations_match_serial_draws_across_dispatches` compares the actual
records from both paths across multiple blocks.

[Replay Concrete 002](gpu-preview-replay.md#concrete-002-at-2k).
The final measured seed median was 1,283 ms at `b66d5e49`. A separate edit of
the column count from 70 to 140 took 213 ms after parallelization and 3,802 ms
before it. The generator alone accounted for 101 and 3,695 ms respectively.
The before and after builds also differ in review fixes. Use the complete
graph for performance claims.

## Reusing compiled programs across edits

Keep program storage separate from the preview image budget. The process shares
bounded caches for function instructions (16 MiB), FX-Map traversal templates
(8 MiB), GPU function programs (4 MiB) and pixel shader programs (2 MiB).
These are accounting limits for retained entries. An active cook can hold an
evicted entry until its last use. Device pipelines stay with their device.
Alternating pixel programs can reuse up to 32 compiled pipelines per device.

To test reuse, alternate two graphs and return to the first. Change seed, image
identity and uniform values independently. Confirm that the program is reused
where its structure permits and each execution reads the new bindings. Then
change an embedded literal, resolved call, input format or function body and
check the result against a fresh compilation. Include cache eviction with a live
borrower. Retaining an image or graph through the program cache would defeat
the last-reader release policy.

## Open regressions and coverage

The opt-in test `worker_publishes_matching_mixed_previews_after_edit_and_undo` failed
the exact 2K normal-map comparison on the GPU integration, selective-cache and
budgeted builds. The earlier dependency-only build passed. All three GPU builds
emitted identical arrays for each side of the comparison.
4,276 of 4,194,304 pixels differed from the CPU reference by at most 0.00001526 in
one RGB channel. Alpha matched. Preserve the exact comparison and investigate the
first differing operation. Matching means or screenshots cannot close this issue.

Track low-memory hardware, simultaneous editor and external GPU workloads, non-NVIDIA
drivers, full exported maps, linked multi-graph projects, and device recovery separately.
The original native UI suite also had six failures reproduced on the dependency-only
baseline `af63c629`. Recheck these when touching the corresponding paths.

- `properties::input::tests::a_tenth_step_shows_one_decimal_in_a_vector_slider`
- `properties::input::tests::exposed_sliders_apply_step_and_allow_values_outside_soft_limits`
- `properties::node::tests::a_parameter_slider_shows_the_decimals_of_its_step`
- `properties::node::tests::instance_properties_show_current_source_values_and_local_overrides`
- `numeric_input::a_negative_decimal_can_be_typed_across_frames`
- `view2d::select_output_switches_between_the_graph_outputs`
