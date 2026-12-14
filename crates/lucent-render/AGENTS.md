# Rendering and performance

- Reuse the existing glass passes, theme inputs and text pipeline. Preserve overlay ordering, clipping, opacity and readable contrast. For shared glass, check that each monitor samples its own backdrop while receiving the same music palette.
- Share compatible device resources across docks. Keep surface dimensions, capture origins and frame state specific to each target. Check resizing, device loss, missing frames and transitions back to live rendering.
- Include every visual input in redraw decisions. A changed tooltip, tint or overlay must invalidate a cached scene. Idle, unchanged scenes should avoid redundant submissions.
- Bound caches and pending uploads. Check resource lifetimes when panels close, displays disconnect and Game Mode starts or ends. Avoid per-frame allocations and synchronous GPU waits on normal render paths.
- For performance claims, compare the same build profile, adapter, monitor layout and workload. Record warm-up, sample duration and an idle baseline. Repeat the triggering action and measure after settling.
- Report private working set, total working set, private commit and GPU memory separately. Avoid adding overlapping counters. A drop after working-set trimming does not establish that allocations were freed. A single high sample does not establish a leak.
- Check the real desktop for visual changes when possible. Capture exclusion and DirectComposition can make ordinary screenshots misleading. Label simulated tests and unverified hardware paths explicitly.
