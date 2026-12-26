// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! CLI entrypoint for emitting PTX or running GPU verification on the local CUDA driver.

use std::env;
use std::process::ExitCode;
use std::time::Instant;

use ptx_host::cublas::{f16_bits_to_f32, f32_to_f16_bits, CublasHandle};
use ptx_host::cuda_driver::{
    CudaContext, CudaError, CudaEvent, CudaStream, DeviceBuffer, PinnedBuffer,
};
use ptx_host::cudnn::{Conv2dDims, Conv2dShape, CudnnHandle};
use ptx_host::launch::{LaunchConfig, MatmulDims, DEFAULT_BLOCK_SIZE};
use ptx_host::ptx::{KernelKind, PtxTarget, TARGET_SM_120, TARGET_SM_70, TARGET_SM_80};

const SENTINEL_BITS: u32 = 0xDEAD_BEEF;
const GUARD_TAIL: usize = 37;
const TEST_COUNTS: &[u32] = &[0, 1, 3, 256, 300, 10_000];
const VEC4_TEST_COUNTS: &[u32] = &[0, 1, 2, 3, 4, 5, 7, 8, 9, 255, 256, 257, 300, 10_003];
const VEC4_GS_MAX_BLOCKS: u32 = 1024;
const REDUCE_TEST_COUNTS: &[u32] = &[0, 1, 3, 31, 32, 33, 256, 1_000, 10_000];
const REDUCE_V4_TEST_COUNTS: &[u32] = &[0, 1, 3, 4, 5, 31, 32, 33, 256, 1_003, 10_003];
const REDUCE_MAX_BLOCKS: u32 = 1024;
const MATMUL_TEST_DIMS: &[(u32, u32, u32)] = &[(1, 1, 1), (17, 19, 23), (128, 128, 128)];
const MATMUL_REGTILED_TEST_DIMS: &[(u32, u32, u32)] = &[
    (1, 1, 1),
    (17, 19, 23),
    (130, 135, 25),
    (132, 136, 28),
    (256, 256, 256),
];
const MATMUL_TF32_TEST_DIMS: &[(u32, u32, u32)] = &[
    (1, 1, 1),
    (17, 19, 23),
    (130, 135, 25),
    (132, 136, 28),
    (256, 256, 256),
];
const CUBLAS_TEST_DIMS: &[(u32, u32, u32)] = &[(17, 19, 23), (256, 256, 256)];
const CUDNN_TEST_SHAPES: &[Conv2dShape] = &[
    Conv2dShape {
        n: 1,
        c: 1,
        h: 8,
        w: 8,
        k: 2,
        fh: 3,
        fw: 3,
        pad_h: 1,
        pad_w: 1,
        stride_h: 1,
        stride_w: 1,
        dilation_h: 1,
        dilation_w: 1,
    },
    Conv2dShape {
        n: 1,
        c: 3,
        h: 9,
        w: 7,
        k: 4,
        fh: 2,
        fw: 5,
        pad_h: 1,
        pad_w: 2,
        stride_h: 1,
        stride_w: 1,
        dilation_h: 1,
        dilation_w: 1,
    },
    Conv2dShape {
        n: 2,
        c: 2,
        h: 11,
        w: 13,
        k: 3,
        fh: 3,
        fw: 3,
        pad_h: 1,
        pad_w: 1,
        stride_h: 2,
        stride_w: 2,
        dilation_h: 1,
        dilation_w: 1,
    },
    Conv2dShape {
        n: 1,
        c: 2,
        h: 10,
        w: 12,
        k: 3,
        fh: 3,
        fw: 3,
        pad_h: 1,
        pad_w: 2,
        stride_h: 1,
        stride_w: 1,
        dilation_h: 2,
        dilation_w: 2,
    },
];
const REUSE_ITERS: usize = 100;
const BENCH_WARMUP: usize = 10;
const BENCH_BW_COUNT_16M: u32 = 16 * 1024 * 1024;
const BENCH_BW_COUNT_64M: u32 = 64 * 1024 * 1024;
const BENCH_BW_ITERS_16M: usize = 50;
const BENCH_BW_ITERS_64M: usize = 20;
const BENCH_PCIE_ITERS: usize = 20;
const BENCH_MATMUL_ITERS_1024: usize = 20;
const BENCH_MATMUL_ITERS_2048: usize = 10;
const BENCH_MATMUL_ITERS_4096: usize = 5;
const BENCH_MATMUL_ITERS_6144: usize = 3;
const ALPHA: f32 = -1.375;

enum Mode {
    Help,
    EmitPtx {
        kernel: KernelKind,
        target: PtxTarget,
    },
    RunTests {
        require_gpu: bool,
        bench: bool,
    },
}

fn usage() -> &'static str {
    "Usage:\n  ptx-host [--run-tests] [--bench] [--require-gpu]\n  ptx-host --emit-ptx [vector_add|vector_add_v4|vector_scale|vector_axpy|reduce_sum_f32|reduce_sum_v4_f32|matmul_tiled_f32|matmul_regtiled_f32|matmul_tf32_tc] [--arch sm_70|sm_80|sm_120]\n  ptx-host --help"
}

fn parse_args() -> Result<Mode, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return Ok(Mode::RunTests {
            require_gpu: false,
            bench: false,
        });
    }

    let mut emit_ptx = false;
    let mut run_tests = false;
    let mut require_gpu = false;
    let mut bench = false;
    let mut kernel = KernelKind::VectorAdd;
    let mut target = TARGET_SM_70;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Mode::Help),
            "--run-tests" => {
                run_tests = true;
                i += 1;
            }
            "--bench" => {
                bench = true;
                i += 1;
            }
            "--require-gpu" => {
                require_gpu = true;
                i += 1;
            }
            "--emit-ptx" => {
                emit_ptx = true;
                if let Some(next) = args.get(i + 1) {
                    if !next.starts_with('-') {
                        kernel = KernelKind::parse(next)
                            .ok_or_else(|| format!("unknown kernel `{next}`"))?;
                        i += 2;
                        continue;
                    }
                }
                i += 1;
            }
            "--arch" => {
                let arch = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value after --arch".to_owned())?;
                target =
                    PtxTarget::from_arch(arch).ok_or_else(|| format!("unknown arch `{arch}`"))?;
                i += 2;
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }

    if emit_ptx && (run_tests || bench) {
        return Err("cannot combine --emit-ptx with --run-tests or --bench".to_owned());
    }
    if emit_ptx {
        Ok(Mode::EmitPtx { kernel, target })
    } else {
        Ok(Mode::RunTests { require_gpu, bench })
    }
}

fn make_inputs(len: usize) -> (Vec<f32>, Vec<f32>) {
    let special_a = [
        -0.0_f32,
        0.0_f32,
        -1.5_f32,
        3.25_f32,
        f32::from_bits(0x0000_0001), // smallest positive subnormal
        f32::from_bits(0x8000_0001), // smallest negative subnormal
        0.1_f32,
        -1024.0625_f32,
    ];
    let special_b = [
        -0.0_f32,
        -0.0_f32,
        1.5_f32,
        -0.75_f32,
        2.0_f32,
        -2.0_f32,
        -0.2_f32,
        512.03125_f32,
    ];

    let mut a = Vec::with_capacity(len);
    let mut b = Vec::with_capacity(len);
    for i in 0..len {
        if i < special_a.len() {
            a.push(special_a[i]);
            b.push(special_b[i]);
        } else {
            let signed = ((i as i32) % 251) - 125;
            let frac = ((i % 16) as f32) / 16.0;
            a.push((signed as f32) * 0.25 + frac);
            b.push((((i * 7) % 197) as i32 - 98) as f32 * 0.125 - frac * 0.5);
        }
    }
    (a, b)
}

fn assert_bit_exact(
    label: &str,
    count: usize,
    actual: &[f32],
    expected: &[f32],
) -> Result<(), String> {
    if actual.len() != expected.len() {
        return Err(format!(
            "{label}: length mismatch {} != {}",
            actual.len(),
            expected.len()
        ));
    }
    for i in 0..actual.len() {
        let ab = actual[i].to_bits();
        let eb = expected[i].to_bits();
        if ab != eb {
            let region = if i < count { "active" } else { "sentinel" };
            return Err(format!(
                "{label} ({region} index {i}, count={count}): got {} (0x{ab:08x}), expected {} (0x{eb:08x})",
                actual[i], expected[i]
            ));
        }
    }
    Ok(())
}

fn assert_close(label: &str, actual: f32, expected: f64, rel_tol: f64) -> Result<(), String> {
    let diff = (f64::from(actual) - expected).abs();
    let limit = rel_tol * expected.abs().max(1.0);
    if !actual.is_finite() || diff > limit {
        return Err(format!(
            "{label}: got {actual}, expected {expected} (diff={diff:.3e}, limit={limit:.3e})"
        ));
    }
    Ok(())
}

fn cpu_matmul_ref(a: &[f32], b: &[f32], m: usize, n: usize, k: usize) -> Vec<f64> {
    let mut c = vec![0.0_f64; m * n];
    for r in 0..m {
        for col in 0..n {
            let mut acc = 0.0_f64;
            for p in 0..k {
                acc += f64::from(a[r * k + p]) * f64::from(b[p * n + col]);
            }
            c[r * n + col] = acc;
        }
    }
    c
}

fn cpu_conv2d_ref(input: &[f32], filter: &[f32], shape: Conv2dShape, dims: Conv2dDims) -> Vec<f64> {
    let n = shape.n as usize;
    let c = shape.c as usize;
    let h = shape.h as usize;
    let w = shape.w as usize;
    let k = shape.k as usize;
    let fh = shape.fh as usize;
    let fw = shape.fw as usize;
    let pad_h = shape.pad_h as isize;
    let pad_w = shape.pad_w as isize;
    let stride_h = shape.stride_h as usize;
    let stride_w = shape.stride_w as usize;
    let dilation_h = shape.dilation_h as usize;
    let dilation_w = shape.dilation_w as usize;
    let out_h = dims.out_h as usize;
    let out_w = dims.out_w as usize;
    let mut out = vec![0.0_f64; dims.output_elems];

    for batch in 0..n {
        for kk in 0..k {
            for oh in 0..out_h {
                for ow in 0..out_w {
                    let mut acc = 0.0_f64;
                    for cc in 0..c {
                        for ky in 0..fh {
                            let ih = (oh * stride_h + ky * dilation_h) as isize - pad_h;
                            if ih < 0 || ih >= h as isize {
                                continue;
                            }
                            for kx in 0..fw {
                                let iw = (ow * stride_w + kx * dilation_w) as isize - pad_w;
                                if iw < 0 || iw >= w as isize {
                                    continue;
                                }
                                let x =
                                    input[((batch * c + cc) * h + ih as usize) * w + iw as usize];
                                let f = filter[((kk * c + cc) * fh + ky) * fw + kx];
                                acc += f64::from(x) * f64::from(f);
                            }
                        }
                    }
                    out[((batch * k + kk) * out_h + oh) * out_w + ow] = acc;
                }
            }
        }
    }
    out
}

fn cudnn_test_values(len: usize, mul: usize, add: usize) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let v = ((i * mul + add) % 29) as i32 - 14;
            let v = if v == 0 { 5 } else { v };
            (v as f32) * 0.125
        })
        .collect()
}

fn verify_target(ctx: &CudaContext, target: PtxTarget) -> Result<(), String> {
    let stream = CudaStream::new(ctx).map_err(|e| format!("create stream: {e}"))?;
    let ev_start = CudaEvent::new(ctx).map_err(|e| format!("create start event: {e}"))?;
    let ev_end = CudaEvent::new(ctx).map_err(|e| format!("create end event: {e}"))?;

    let mod_add = ctx
        .load_ptx(&KernelKind::VectorAdd.emit(target))
        .map_err(|e| format!("load vector_add ({}): {e}", target.arch))?;
    let mod_add_v4 = ctx
        .load_ptx(&KernelKind::VectorAddV4.emit(target))
        .map_err(|e| format!("load vector_add_v4 ({}): {e}", target.arch))?;
    let mod_scale = ctx
        .load_ptx(&KernelKind::VectorScale.emit(target))
        .map_err(|e| format!("load vector_scale ({}): {e}", target.arch))?;
    let mod_axpy = ctx
        .load_ptx(&KernelKind::VectorAxpy.emit(target))
        .map_err(|e| format!("load vector_axpy ({}): {e}", target.arch))?;
    let mod_reduce = ctx
        .load_ptx(&KernelKind::ReduceSumF32.emit(target))
        .map_err(|e| format!("load reduce_sum_f32 ({}): {e}", target.arch))?;
    let mod_reduce_v4 = ctx
        .load_ptx(&KernelKind::ReduceSumV4F32.emit(target))
        .map_err(|e| format!("load reduce_sum_v4_f32 ({}): {e}", target.arch))?;
    let mod_matmul = ctx
        .load_ptx(&KernelKind::MatmulTiledF32.emit(target))
        .map_err(|e| format!("load matmul_tiled_f32 ({}): {e}", target.arch))?;
    let mod_matmul_rt = ctx
        .load_ptx(&KernelKind::MatmulRegtiledF32.emit(target))
        .map_err(|e| format!("load matmul_regtiled_f32 ({}): {e}", target.arch))?;

    let fn_add = mod_add
        .function(KernelKind::VectorAdd.name())
        .map_err(|e| format!("lookup vector_add: {e}"))?;
    let fn_add_v4 = mod_add_v4
        .function(KernelKind::VectorAddV4.name())
        .map_err(|e| format!("lookup vector_add_v4: {e}"))?;
    let fn_scale = mod_scale
        .function(KernelKind::VectorScale.name())
        .map_err(|e| format!("lookup vector_scale: {e}"))?;
    let fn_axpy = mod_axpy
        .function(KernelKind::VectorAxpy.name())
        .map_err(|e| format!("lookup vector_axpy: {e}"))?;
    let fn_reduce = mod_reduce
        .function(KernelKind::ReduceSumF32.name())
        .map_err(|e| format!("lookup reduce_sum_f32: {e}"))?;
    let fn_reduce_v4 = mod_reduce_v4
        .function(KernelKind::ReduceSumV4F32.name())
        .map_err(|e| format!("lookup reduce_sum_v4_f32: {e}"))?;
    let fn_matmul = mod_matmul
        .function(KernelKind::MatmulTiledF32.name())
        .map_err(|e| format!("lookup matmul_tiled_f32: {e}"))?;
    let fn_matmul_rt = mod_matmul_rt
        .function(KernelKind::MatmulRegtiledF32.name())
        .map_err(|e| format!("lookup matmul_regtiled_f32: {e}"))?;

    let max_elem = *TEST_COUNTS
        .iter()
        .chain(VEC4_TEST_COUNTS.iter())
        .chain(REDUCE_TEST_COUNTS.iter())
        .chain(REDUCE_V4_TEST_COUNTS.iter())
        .max()
        .unwrap_or(&0) as usize;
    let max_alloc = max_elem + GUARD_TAIL;
    let (a_full, b_full) = make_inputs(max_alloc);
    let sentinel = f32::from_bits(SENTINEL_BITS);

    // Reusable device allocations across every count and kernel launch.
    let mut d_a = DeviceBuffer::from_slice(ctx, &a_full).map_err(|e| format!("upload a: {e}"))?;
    let mut d_b = DeviceBuffer::from_slice(ctx, &b_full).map_err(|e| format!("upload b: {e}"))?;
    let mut d_out =
        DeviceBuffer::<f32>::alloc(ctx, max_alloc).map_err(|e| format!("alloc out: {e}"))?;
    let mut host_out = vec![sentinel; max_alloc];
    let mut expected = vec![sentinel; max_alloc];
    let sentinel_vec = vec![sentinel; max_alloc];

    for &count in TEST_COUNTS {
        let n = count as usize;
        let len = n + GUARD_TAIL;

        // 1. vector_add
        d_out
            .copy_from_slice(&sentinel_vec)
            .map_err(|e| format!("seed sentinel: {e}"))?;
        fn_add
            .launch_vector_add(&d_a, &d_b, &mut d_out, count, DEFAULT_BLOCK_SIZE)
            .map_err(|e| format!("vector_add ({}, count={count}): {e}", target.arch))?;
        d_out
            .copy_to_slice(&mut host_out)
            .map_err(|e| format!("download vector_add: {e}"))?;
        expected.fill(sentinel);
        for i in 0..n {
            expected[i] = a_full[i] + b_full[i];
        }
        assert_bit_exact(
            &format!("{} vector_add", target.arch),
            n,
            &host_out[..len],
            &expected[..len],
        )?;

        // 2. vector_scale
        d_out
            .copy_from_slice(&sentinel_vec)
            .map_err(|e| format!("seed sentinel: {e}"))?;
        fn_scale
            .launch_vector_scale(&d_a, &mut d_out, ALPHA, count, DEFAULT_BLOCK_SIZE)
            .map_err(|e| format!("vector_scale ({}, count={count}): {e}", target.arch))?;
        d_out
            .copy_to_slice(&mut host_out)
            .map_err(|e| format!("download vector_scale: {e}"))?;
        expected.fill(sentinel);
        for i in 0..n {
            expected[i] = ALPHA * a_full[i];
        }
        assert_bit_exact(
            &format!("{} vector_scale", target.arch),
            n,
            &host_out[..len],
            &expected[..len],
        )?;

        // 3. vector_axpy (single-rounding FMA)
        d_out
            .copy_from_slice(&sentinel_vec)
            .map_err(|e| format!("seed sentinel: {e}"))?;
        fn_axpy
            .launch_vector_axpy(&d_a, &d_b, &mut d_out, ALPHA, count, DEFAULT_BLOCK_SIZE)
            .map_err(|e| format!("vector_axpy ({}, count={count}): {e}", target.arch))?;
        d_out
            .copy_to_slice(&mut host_out)
            .map_err(|e| format!("download vector_axpy: {e}"))?;
        expected.fill(sentinel);
        for i in 0..n {
            expected[i] = ALPHA.mul_add(a_full[i], b_full[i]);
        }
        assert_bit_exact(
            &format!("{} vector_axpy", target.arch),
            n,
            &host_out[..len],
            &expected[..len],
        )?;
    }

    // 4. vector_add_v4 on stream (both full vec4 grid and capped grid-stride, non-multiples of 4/8 + sentinel tail)
    for &count in VEC4_TEST_COUNTS {
        let n = count as usize;
        let len = n + GUARD_TAIL;
        d_out
            .copy_from_slice(&sentinel_vec)
            .map_err(|e| format!("seed sentinel v4: {e}"))?;
        let cfg = LaunchConfig::for_elementwise_vec4(count, DEFAULT_BLOCK_SIZE)
            .map_err(|e| format!("cfg v4: {e}"))?;
        fn_add_v4
            .launch_vector_add_v4_on_stream(&d_a, &d_b, &mut d_out, cfg, &stream)
            .map_err(|e| format!("vector_add_v4 ({}, count={count}): {e}", target.arch))?;
        stream.sync().map_err(|e| format!("sync v4: {e}"))?;
        d_out
            .copy_to_slice(&mut host_out)
            .map_err(|e| format!("download vector_add_v4: {e}"))?;
        expected.fill(sentinel);
        for i in 0..n {
            expected[i] = a_full[i] + b_full[i];
        }
        assert_bit_exact(
            &format!("{} vector_add_v4", target.arch),
            n,
            &host_out[..len],
            &expected[..len],
        )?;

        // Also verify capped grid-stride path on the exact same counts.
        d_out
            .copy_from_slice(&sentinel_vec)
            .map_err(|e| format!("seed sentinel v4_gs: {e}"))?;
        let cfg_gs = LaunchConfig::for_elementwise_vec4_grid_stride(
            count,
            DEFAULT_BLOCK_SIZE,
            VEC4_GS_MAX_BLOCKS,
        )
        .map_err(|e| format!("cfg v4_gs: {e}"))?;
        fn_add_v4
            .launch_vector_add_v4_grid_stride_on_stream(&d_a, &d_b, &mut d_out, cfg_gs, &stream)
            .map_err(|e| format!("vector_add_v4_gs ({}, count={count}): {e}", target.arch))?;
        stream.sync().map_err(|e| format!("sync v4_gs: {e}"))?;
        d_out
            .copy_to_slice(&mut host_out)
            .map_err(|e| format!("download vector_add_v4_gs: {e}"))?;
        assert_bit_exact(
            &format!("{} vector_add_v4_gs", target.arch),
            n,
            &host_out[..len],
            &expected[..len],
        )?;
    }

    // 5. reduce_sum_f32 (exact integer sums + fractional tolerance check)
    let int_inputs: Vec<f32> = (0..max_alloc)
        .map(|i| (((i * 3) % 17) as i32 - 8) as f32)
        .collect();
    let d_int =
        DeviceBuffer::from_slice(ctx, &int_inputs).map_err(|e| format!("upload int: {e}"))?;
    let mut d_partial = DeviceBuffer::<f32>::alloc(ctx, REDUCE_MAX_BLOCKS as usize)
        .map_err(|e| format!("alloc partial: {e}"))?;
    let mut host_partial = vec![0.0_f32; REDUCE_MAX_BLOCKS as usize];

    for &count in REDUCE_TEST_COUNTS {
        let cfg = LaunchConfig::for_reduce_256(count, REDUCE_MAX_BLOCKS)
            .map_err(|e| format!("cfg reduce: {e}"))?;
        fn_reduce
            .launch_reduce_sum_f32_on_stream(&d_int, &mut d_partial, cfg, &stream)
            .map_err(|e| format!("reduce_sum_f32 ({}, count={count}): {e}", target.arch))?;
        stream.sync().map_err(|e| format!("sync reduce: {e}"))?;
        if cfg.is_noop() {
            continue;
        }
        d_partial
            .copy_to_slice(&mut host_partial)
            .map_err(|e| format!("download partial: {e}"))?;
        let blocks = cfg.grid.x as usize;
        let gpu_sum: f32 = host_partial[..blocks].iter().copied().sum();
        let cpu_sum: i64 = int_inputs[..count as usize].iter().map(|&v| v as i64).sum();
        let exp_f32 = cpu_sum as f32;
        if gpu_sum.to_bits() != exp_f32.to_bits() {
            return Err(format!(
                "{} reduce_sum_f32 (count={count}): got {gpu_sum} (0x{:08x}), expected {exp_f32} (0x{:08x})",
                target.arch,
                gpu_sum.to_bits(),
                exp_f32.to_bits()
            ));
        }
    }
    let frac_count = 10_000u32;
    let frac_cfg = LaunchConfig::for_reduce_256(frac_count, REDUCE_MAX_BLOCKS)
        .map_err(|e| format!("cfg frac reduce: {e}"))?;
    fn_reduce
        .launch_reduce_sum_f32_on_stream(&d_a, &mut d_partial, frac_cfg, &stream)
        .map_err(|e| format!("reduce_sum_f32 frac ({}): {e}", target.arch))?;
    stream
        .sync()
        .map_err(|e| format!("sync frac reduce: {e}"))?;
    d_partial
        .copy_to_slice(&mut host_partial)
        .map_err(|e| format!("download frac partial: {e}"))?;
    let frac_gpu: f64 = host_partial[..frac_cfg.grid.x as usize]
        .iter()
        .map(|&v| f64::from(v))
        .sum();
    let frac_cpu: f64 = a_full[..frac_count as usize]
        .iter()
        .map(|&v| f64::from(v))
        .sum();
    assert_close(
        &format!("{} reduce_sum_f32 frac", target.arch),
        frac_gpu as f32,
        frac_cpu,
        1e-4,
    )?;

    // 5b. reduce_sum_v4_f32 (exact integer sums + fractional tolerance check)
    for &count in REDUCE_V4_TEST_COUNTS {
        let cfg = LaunchConfig::for_reduce_256(count, REDUCE_MAX_BLOCKS)
            .map_err(|e| format!("cfg reduce_v4: {e}"))?;
        fn_reduce_v4
            .launch_reduce_sum_v4_f32_on_stream(&d_int, &mut d_partial, cfg, &stream)
            .map_err(|e| format!("reduce_sum_v4_f32 ({}, count={count}): {e}", target.arch))?;
        stream.sync().map_err(|e| format!("sync reduce_v4: {e}"))?;
        if cfg.is_noop() {
            continue;
        }
        d_partial
            .copy_to_slice(&mut host_partial)
            .map_err(|e| format!("download partial v4: {e}"))?;
        let blocks = cfg.grid.x as usize;
        let gpu_sum: f32 = host_partial[..blocks].iter().copied().sum();
        let cpu_sum: i64 = int_inputs[..count as usize].iter().map(|&v| v as i64).sum();
        let exp_f32 = cpu_sum as f32;
        if gpu_sum.to_bits() != exp_f32.to_bits() {
            return Err(format!(
                "{} reduce_sum_v4_f32 (count={count}): got {gpu_sum} (0x{:08x}), expected {exp_f32} (0x{:08x})",
                target.arch,
                gpu_sum.to_bits(),
                exp_f32.to_bits()
            ));
        }
    }
    let frac_v4_count = 10_003u32;
    let frac_v4_cfg = LaunchConfig::for_reduce_256(frac_v4_count, REDUCE_MAX_BLOCKS)
        .map_err(|e| format!("cfg frac reduce_v4: {e}"))?;
    fn_reduce_v4
        .launch_reduce_sum_v4_f32_on_stream(&d_a, &mut d_partial, frac_v4_cfg, &stream)
        .map_err(|e| format!("reduce_sum_v4_f32 frac ({}): {e}", target.arch))?;
    stream
        .sync()
        .map_err(|e| format!("sync frac reduce_v4: {e}"))?;
    d_partial
        .copy_to_slice(&mut host_partial)
        .map_err(|e| format!("download frac partial v4: {e}"))?;
    let frac_v4_gpu: f64 = host_partial[..frac_v4_cfg.grid.x as usize]
        .iter()
        .map(|&v| f64::from(v))
        .sum();
    let frac_v4_cpu: f64 = a_full[..frac_v4_count as usize]
        .iter()
        .map(|&v| f64::from(v))
        .sum();
    assert_close(
        &format!("{} reduce_sum_v4_f32 frac", target.arch),
        frac_v4_gpu as f32,
        frac_v4_cpu,
        1e-4,
    )?;

    // 6. matmul_tiled_f32 (exact integer tiles + odd dims + sentinel tail + fractional)
    for &(m, n, k) in MATMUL_TEST_DIMS {
        let (mu, nu, ku) = (m as usize, n as usize, k as usize);
        let a_mat: Vec<f32> = (0..mu * ku)
            .map(|i| (((i * 7 + 3) % 11) as i32 - 5) as f32)
            .collect();
        let b_mat: Vec<f32> = (0..ku * nu)
            .map(|i| (((i * 5 + 1) % 9) as i32 - 4) as f32)
            .collect();
        let c_len = mu * nu + GUARD_TAIL;
        let d_ma = DeviceBuffer::from_slice(ctx, &a_mat).map_err(|e| format!("upload ma: {e}"))?;
        let d_mb = DeviceBuffer::from_slice(ctx, &b_mat).map_err(|e| format!("upload mb: {e}"))?;
        let mut d_mc = DeviceBuffer::from_slice(ctx, &vec![sentinel; c_len])
            .map_err(|e| format!("mc: {e}"))?;
        fn_matmul
            .launch_matmul_tiled_f32_on_stream(
                &d_ma,
                &d_mb,
                &mut d_mc,
                MatmulDims::new(m, n, k),
                &stream,
            )
            .map_err(|e| format!("matmul ({}, {m}x{n}x{k}): {e}", target.arch))?;
        stream.sync().map_err(|e| format!("sync matmul: {e}"))?;
        let mut c_host = vec![0.0_f32; c_len];
        d_mc.copy_to_slice(&mut c_host)
            .map_err(|e| format!("download mc: {e}"))?;
        let c_ref = cpu_matmul_ref(&a_mat, &b_mat, mu, nu, ku);
        let mut c_exp = vec![sentinel; c_len];
        for i in 0..mu * nu {
            c_exp[i] = c_ref[i] as f32;
        }
        assert_bit_exact(
            &format!("{} matmul_tiled_f32 {m}x{n}x{k}", target.arch),
            mu * nu,
            &c_host,
            &c_exp,
        )?;
    }
    // Fractional 17x19x23 matmul check
    {
        let (m, n, k) = (17u32, 19u32, 23u32);
        let (mu, nu, ku) = (m as usize, n as usize, k as usize);
        let a_mat: Vec<f32> = (0..mu * ku)
            .map(|i| ((i % 29) as f32 - 14.0) * 0.1)
            .collect();
        let b_mat: Vec<f32> = (0..ku * nu)
            .map(|i| ((i % 31) as f32 - 15.0) * 0.05)
            .collect();
        let d_ma = DeviceBuffer::from_slice(ctx, &a_mat).map_err(|e| format!("upload fma: {e}"))?;
        let d_mb = DeviceBuffer::from_slice(ctx, &b_mat).map_err(|e| format!("upload fmb: {e}"))?;
        let mut d_mc =
            DeviceBuffer::<f32>::alloc(ctx, mu * nu).map_err(|e| format!("alloc fmc: {e}"))?;
        fn_matmul
            .launch_matmul_tiled_f32_on_stream(
                &d_ma,
                &d_mb,
                &mut d_mc,
                MatmulDims::new(m, n, k),
                &stream,
            )
            .map_err(|e| format!("matmul frac ({}): {e}", target.arch))?;
        stream
            .sync()
            .map_err(|e| format!("sync frac matmul: {e}"))?;
        let mut c_host = vec![0.0_f32; mu * nu];
        d_mc.copy_to_slice(&mut c_host)
            .map_err(|e| format!("download fmc: {e}"))?;
        let c_ref = cpu_matmul_ref(&a_mat, &b_mat, mu, nu, ku);
        for (i, &actual) in c_host.iter().enumerate() {
            assert_close(
                &format!("{} matmul frac idx={i}", target.arch),
                actual,
                c_ref[i],
                1e-4,
            )?;
        }
    }

    // 6b. matmul_regtiled_f32 (1x1x1, 17x19x23, 130x135x25, 256x256x256 + sentinel tail)
    for &(m, n, k) in MATMUL_REGTILED_TEST_DIMS {
        let (mu, nu, ku) = (m as usize, n as usize, k as usize);
        let a_mat: Vec<f32> = (0..mu * ku)
            .map(|i| (((i * 7 + 3) % 11) as i32 - 5) as f32)
            .collect();
        let b_mat: Vec<f32> = (0..ku * nu)
            .map(|i| (((i * 5 + 1) % 9) as i32 - 4) as f32)
            .collect();
        let c_len = mu * nu + GUARD_TAIL;
        let d_ma = DeviceBuffer::from_slice(ctx, &a_mat).map_err(|e| format!("upload rma: {e}"))?;
        let d_mb = DeviceBuffer::from_slice(ctx, &b_mat).map_err(|e| format!("upload rmb: {e}"))?;
        let mut d_mc = DeviceBuffer::from_slice(ctx, &vec![sentinel; c_len])
            .map_err(|e| format!("rmc: {e}"))?;
        fn_matmul_rt
            .launch_matmul_regtiled_f32_on_stream(
                &d_ma,
                &d_mb,
                &mut d_mc,
                MatmulDims::new(m, n, k),
                &stream,
            )
            .map_err(|e| format!("matmul_regtiled ({}, {m}x{n}x{k}): {e}", target.arch))?;
        stream
            .sync()
            .map_err(|e| format!("sync matmul_regtiled: {e}"))?;
        let mut c_host = vec![0.0_f32; c_len];
        d_mc.copy_to_slice(&mut c_host)
            .map_err(|e| format!("download rmc: {e}"))?;
        let c_ref = cpu_matmul_ref(&a_mat, &b_mat, mu, nu, ku);
        let mut c_exp = vec![sentinel; c_len];
        for i in 0..mu * nu {
            c_exp[i] = c_ref[i] as f32;
        }
        assert_bit_exact(
            &format!("{} matmul_regtiled_f32 {m}x{n}x{k}", target.arch),
            mu * nu,
            &c_host,
            &c_exp,
        )?;
    }

    // 6c. matmul_tf32_tc (pure PTX Tensor Core kernel, sm_80+ targets only)
    let mut kernels_verified = 8usize;
    if target.arch != "sm_70" {
        let mod_tc = ctx
            .load_ptx(&KernelKind::MatmulTf32Tc.emit(target))
            .map_err(|e| format!("load matmul_tf32_tc ({}): {e}", target.arch))?;
        let fn_tc = mod_tc
            .function(KernelKind::MatmulTf32Tc.name())
            .map_err(|e| format!("lookup matmul_tf32_tc: {e}"))?;
        for &(m, n, k) in MATMUL_TF32_TEST_DIMS {
            let (mu, nu, ku) = (m as usize, n as usize, k as usize);
            let a_mat: Vec<f32> = (0..mu * ku)
                .map(|i| (((i * 7 + 3) % 11) as i32 - 5) as f32)
                .collect();
            let b_mat: Vec<f32> = (0..ku * nu)
                .map(|i| (((i * 5 + 1) % 9) as i32 - 4) as f32)
                .collect();
            let c_len = mu * nu + GUARD_TAIL;
            let d_ma =
                DeviceBuffer::from_slice(ctx, &a_mat).map_err(|e| format!("upload tc a: {e}"))?;
            let d_mb =
                DeviceBuffer::from_slice(ctx, &b_mat).map_err(|e| format!("upload tc b: {e}"))?;
            let mut d_mc = DeviceBuffer::from_slice(ctx, &vec![sentinel; c_len])
                .map_err(|e| format!("tc c: {e}"))?;
            fn_tc
                .launch_matmul_tf32_tc_on_stream(
                    &d_ma,
                    &d_mb,
                    &mut d_mc,
                    MatmulDims::new(m, n, k),
                    &stream,
                )
                .map_err(|e| format!("matmul_tf32_tc ({}, {m}x{n}x{k}): {e}", target.arch))?;
            stream
                .sync()
                .map_err(|e| format!("sync matmul_tf32_tc: {e}"))?;
            let mut c_host = vec![0.0_f32; c_len];
            d_mc.copy_to_slice(&mut c_host)
                .map_err(|e| format!("download tc c: {e}"))?;
            let c_ref = cpu_matmul_ref(&a_mat, &b_mat, mu, nu, ku);
            let mut c_exp = vec![sentinel; c_len];
            for i in 0..mu * nu {
                c_exp[i] = c_ref[i] as f32;
            }
            assert_bit_exact(
                &format!("{} matmul_tf32_tc {m}x{n}x{k}", target.arch),
                mu * nu,
                &c_host,
                &c_exp,
            )?;
        }
        // Fractional 256x256x256 TF32 accuracy check (rel_tol < 5e-3).
        {
            let (m, n, k) = (256u32, 256u32, 256u32);
            let (mu, nu, ku) = (m as usize, n as usize, k as usize);
            let a_mat: Vec<f32> = (0..mu * ku)
                .map(|i| ((i % 29) as f32 - 14.0) * 0.1)
                .collect();
            let b_mat: Vec<f32> = (0..ku * nu)
                .map(|i| ((i % 31) as f32 - 15.0) * 0.05)
                .collect();
            let d_ma =
                DeviceBuffer::from_slice(ctx, &a_mat).map_err(|e| format!("upload tcf a: {e}"))?;
            let d_mb =
                DeviceBuffer::from_slice(ctx, &b_mat).map_err(|e| format!("upload tcf b: {e}"))?;
            let mut d_mc = DeviceBuffer::<f32>::alloc(ctx, mu * nu)
                .map_err(|e| format!("alloc tcf c: {e}"))?;
            fn_tc
                .launch_matmul_tf32_tc_on_stream(
                    &d_ma,
                    &d_mb,
                    &mut d_mc,
                    MatmulDims::new(m, n, k),
                    &stream,
                )
                .map_err(|e| format!("matmul_tf32_tc frac ({}): {e}", target.arch))?;
            stream
                .sync()
                .map_err(|e| format!("sync matmul_tf32_tc frac: {e}"))?;
            let mut c_host = vec![0.0_f32; mu * nu];
            d_mc.copy_to_slice(&mut c_host)
                .map_err(|e| format!("download tcf c: {e}"))?;
            let c_ref = cpu_matmul_ref(&a_mat, &b_mat, mu, nu, ku);
            for (i, &actual) in c_host.iter().enumerate() {
                assert_close(
                    &format!("{} matmul_tf32_tc frac idx={i}", target.arch),
                    actual,
                    c_ref[i],
                    5e-3,
                )?;
            }
        }
        kernels_verified = 9;
    }

    // 7. PinnedBuffer async H2D -> vector_add_v4 -> D2H round-trip with CudaEvent timing
    let rt_count = 10_003u32;
    let rt_len = rt_count as usize;
    let mut h_in_a = PinnedBuffer::<f32>::alloc(ctx, rt_len).map_err(|e| format!("pin a: {e}"))?;
    let mut h_in_b = PinnedBuffer::<f32>::alloc(ctx, rt_len).map_err(|e| format!("pin b: {e}"))?;
    let mut h_out = PinnedBuffer::<f32>::alloc(ctx, rt_len).map_err(|e| format!("pin out: {e}"))?;
    h_in_a.as_mut_slice().copy_from_slice(&a_full[..rt_len]);
    h_in_b.as_mut_slice().copy_from_slice(&b_full[..rt_len]);
    let mut d_rt_a = DeviceBuffer::<f32>::alloc(ctx, rt_len).map_err(|e| format!("rt a: {e}"))?;
    let mut d_rt_b = DeviceBuffer::<f32>::alloc(ctx, rt_len).map_err(|e| format!("rt b: {e}"))?;
    let mut d_rt_out =
        DeviceBuffer::<f32>::alloc(ctx, rt_len).map_err(|e| format!("rt out: {e}"))?;
    let rt_cfg = LaunchConfig::for_elementwise_vec4(rt_count, DEFAULT_BLOCK_SIZE)
        .map_err(|e| format!("rt cfg: {e}"))?;

    ev_start
        .record(&stream)
        .map_err(|e| format!("ev start: {e}"))?;
    h_in_a
        .copy_to_device_async(&mut d_rt_a, &stream)
        .map_err(|e| format!("async h2d a: {e}"))?;
    h_in_b
        .copy_to_device_async(&mut d_rt_b, &stream)
        .map_err(|e| format!("async h2d b: {e}"))?;
    fn_add_v4
        .launch_vector_add_v4_on_stream(&d_rt_a, &d_rt_b, &mut d_rt_out, rt_cfg, &stream)
        .map_err(|e| format!("rt v4: {e}"))?;
    h_out
        .copy_from_device_async(&d_rt_out, &stream)
        .map_err(|e| format!("async d2h out: {e}"))?;
    ev_end.record(&stream).map_err(|e| format!("ev end: {e}"))?;
    ev_end.sync().map_err(|e| format!("ev sync: {e}"))?;
    let rt_ms = CudaEvent::elapsed_ms(&ev_start, &ev_end).map_err(|e| format!("elapsed: {e}"))?;
    if !rt_ms.is_finite() || rt_ms < 0.0 {
        return Err(format!("invalid CudaEvent elapsed_ms: {rt_ms}"));
    }
    let rt_exp: Vec<f32> = (0..rt_len).map(|i| a_full[i] + b_full[i]).collect();
    assert_bit_exact(
        &format!("{} pinned_async_v4_roundtrip", target.arch),
        rt_len,
        h_out.as_slice(),
        &rt_exp,
    )?;

    // Verify zero-length DeviceBuffer and PinnedBuffer edge cases.
    let d_empty_a = DeviceBuffer::<f32>::alloc(ctx, 0).map_err(|e| format!("empty a: {e}"))?;
    let d_empty_b = DeviceBuffer::<f32>::alloc(ctx, 0).map_err(|e| format!("empty b: {e}"))?;
    let mut d_empty_out =
        DeviceBuffer::<f32>::alloc(ctx, 0).map_err(|e| format!("empty out: {e}"))?;
    let p_empty = PinnedBuffer::<f32>::alloc(ctx, 0).map_err(|e| format!("empty pin: {e}"))?;
    p_empty
        .copy_to_device_async(&mut d_empty_out, &stream)
        .map_err(|e| format!("empty async h2d: {e}"))?;
    fn_add
        .launch_vector_add(
            &d_empty_a,
            &d_empty_b,
            &mut d_empty_out,
            0,
            DEFAULT_BLOCK_SIZE,
        )
        .map_err(|e| format!("empty vector_add: {e}"))?;
    let empty_v4 = LaunchConfig::for_elementwise_vec4(0, DEFAULT_BLOCK_SIZE)
        .map_err(|e| format!("empty v4 cfg: {e}"))?;
    fn_add_v4
        .launch_vector_add_v4_on_stream(&d_empty_a, &d_empty_b, &mut d_empty_out, empty_v4, &stream)
        .map_err(|e| format!("empty vector_add_v4: {e}"))?;

    // Reuse existing buffers across REUSE_ITERS launches (zero reallocations inside loop).
    d_a.copy_from_slice(&a_full)
        .map_err(|e| format!("reupload a: {e}"))?;
    d_b.copy_from_slice(&b_full)
        .map_err(|e| format!("reupload b: {e}"))?;
    let bench_count = 10_000u32;
    let start = Instant::now();
    for _ in 0..REUSE_ITERS {
        fn_axpy
            .launch_vector_axpy(
                &d_a,
                &d_b,
                &mut d_out,
                ALPHA,
                bench_count,
                DEFAULT_BLOCK_SIZE,
            )
            .map_err(|e| format!("reuse loop axpy: {e}"))?;
    }
    let elapsed = start.elapsed();
    let per_iter_us = elapsed.as_secs_f64() * 1_000_000.0 / (REUSE_ITERS as f64);

    println!(
        "PASS target={} ptx={} kernels={kernels_verified} counts=bit-exact sentinel_tail={} pinned_rt={:.3} ms reuse={}x axpy(n={}) avg={:.1} us/launch",
        target.arch, target.version, GUARD_TAIL, rt_ms, REUSE_ITERS, bench_count, per_iter_us
    );
    Ok(())
}

fn verify_cublas(ctx: &CudaContext) -> Result<(), String> {
    let cublas = match CublasHandle::new(ctx) {
        Ok(h) => h,
        Err(CudaError::DriverUnavailable(reason)) => {
            println!("SKIP cuBLAS: {reason}");
            return Ok(());
        }
        Err(err) => return Err(format!("init cuBLAS: {err}")),
    };
    let stream = CudaStream::new(ctx).map_err(|e| format!("create cublas stream: {e}"))?;

    for &(m, n, k) in CUBLAS_TEST_DIMS {
        let (mu, nu, ku) = (m as usize, n as usize, k as usize);
        let a_mat: Vec<f32> = (0..mu * ku)
            .map(|i| ((i % 29) as f32 - 14.0) * 0.1)
            .collect();
        let b_mat: Vec<f32> = (0..ku * nu)
            .map(|i| ((i % 31) as f32 - 15.0) * 0.05)
            .collect();
        let c_ref = cpu_matmul_ref(&a_mat, &b_mat, mu, nu, ku);
        let d_ma = DeviceBuffer::from_slice(ctx, &a_mat).map_err(|e| format!("cb ma: {e}"))?;
        let d_mb = DeviceBuffer::from_slice(ctx, &b_mat).map_err(|e| format!("cb mb: {e}"))?;
        let mut d_mc =
            DeviceBuffer::<f32>::alloc(ctx, mu * nu).map_err(|e| format!("cb mc: {e}"))?;
        let mut c_host = vec![0.0_f32; mu * nu];

        cublas
            .sgemm_f32(&d_ma, &d_mb, &mut d_mc, MatmulDims::new(m, n, k), &stream)
            .map_err(|e| format!("cublas sgemm {m}x{n}x{k}: {e}"))?;
        stream.sync().map_err(|e| format!("sync cb fp32: {e}"))?;
        d_mc.copy_to_slice(&mut c_host)
            .map_err(|e| format!("dl cb fp32: {e}"))?;
        let mut max_rel_fp32 = 0.0_f64;
        for (i, &actual) in c_host.iter().enumerate() {
            assert_close(
                &format!("cublas sgemm_f32 {m}x{n}x{k} idx={i}"),
                actual,
                c_ref[i],
                1e-4,
            )?;
            let rel = (f64::from(actual) - c_ref[i]).abs() / c_ref[i].abs().max(1.0);
            if rel > max_rel_fp32 {
                max_rel_fp32 = rel;
            }
        }

        cublas
            .gemm_tf32(&d_ma, &d_mb, &mut d_mc, MatmulDims::new(m, n, k), &stream)
            .map_err(|e| format!("cublas tf32 {m}x{n}x{k}: {e}"))?;
        stream.sync().map_err(|e| format!("sync cb tf32: {e}"))?;
        d_mc.copy_to_slice(&mut c_host)
            .map_err(|e| format!("dl cb tf32: {e}"))?;
        let mut max_rel_tf32 = 0.0_f64;
        for (i, &actual) in c_host.iter().enumerate() {
            assert_close(
                &format!("cublas gemm_tf32 {m}x{n}x{k} idx={i}"),
                actual,
                c_ref[i],
                1e-2,
            )?;
            let rel = (f64::from(actual) - c_ref[i]).abs() / c_ref[i].abs().max(1.0);
            if rel > max_rel_tf32 {
                max_rel_tf32 = rel;
            }
        }

        let a_f16: Vec<u16> = a_mat.iter().map(|&v| f32_to_f16_bits(v)).collect();
        let b_f16: Vec<u16> = b_mat.iter().map(|&v| f32_to_f16_bits(v)).collect();
        let d_ma16 = DeviceBuffer::from_slice(ctx, &a_f16).map_err(|e| format!("cb ma16: {e}"))?;
        let d_mb16 = DeviceBuffer::from_slice(ctx, &b_f16).map_err(|e| format!("cb mb16: {e}"))?;
        let mut d_mc16 =
            DeviceBuffer::<u16>::alloc(ctx, mu * nu).map_err(|e| format!("cb mc16: {e}"))?;
        let mut c16_host = vec![0u16; mu * nu];

        cublas
            .gemm_f16_f32accum(
                &d_ma16,
                &d_mb16,
                &mut d_mc,
                MatmulDims::new(m, n, k),
                &stream,
            )
            .map_err(|e| format!("cublas f16->f32 {m}x{n}x{k}: {e}"))?;
        stream
            .sync()
            .map_err(|e| format!("sync cb f16->f32: {e}"))?;
        d_mc.copy_to_slice(&mut c_host)
            .map_err(|e| format!("dl cb f16->f32: {e}"))?;
        let mut max_rel_f16_32 = 0.0_f64;
        for (i, &actual) in c_host.iter().enumerate() {
            assert_close(
                &format!("cublas gemm_f16_f32accum {m}x{n}x{k} idx={i}"),
                actual,
                c_ref[i],
                2e-2,
            )?;
            let rel = (f64::from(actual) - c_ref[i]).abs() / c_ref[i].abs().max(1.0);
            if rel > max_rel_f16_32 {
                max_rel_f16_32 = rel;
            }
        }

        cublas
            .gemm_f16(
                &d_ma16,
                &d_mb16,
                &mut d_mc16,
                MatmulDims::new(m, n, k),
                &stream,
            )
            .map_err(|e| format!("cublas f16 {m}x{n}x{k}: {e}"))?;
        stream.sync().map_err(|e| format!("sync cb f16: {e}"))?;
        d_mc16
            .copy_to_slice(&mut c16_host)
            .map_err(|e| format!("dl cb f16: {e}"))?;
        let mut max_rel_f16 = 0.0_f64;
        for (i, &bits) in c16_host.iter().enumerate() {
            let actual = f16_bits_to_f32(bits);
            assert_close(
                &format!("cublas gemm_f16 {m}x{n}x{k} idx={i}"),
                actual,
                c_ref[i],
                3e-2,
            )?;
            let rel = (f64::from(actual) - c_ref[i]).abs() / c_ref[i].abs().max(1.0);
            if rel > max_rel_f16 {
                max_rel_f16 = rel;
            }
        }

        println!(
            "PASS cublas {m}x{n}x{k} | sgemm_f32 max_rel={max_rel_fp32:.2e} | gemm_tf32 max_rel={max_rel_tf32:.2e} | f16_f32acc max_rel={max_rel_f16_32:.2e} | f16_tc max_rel={max_rel_f16:.2e}"
        );
    }
    Ok(())
}

fn verify_cudnn(ctx: &CudaContext) -> Result<(), String> {
    let cudnn = match CudnnHandle::new(ctx) {
        Ok(h) => h,
        Err(CudaError::DriverUnavailable(reason)) => {
            println!("SKIP cuDNN: {reason}");
            return Ok(());
        }
        Err(err) => return Err(format!("init cuDNN: {err}")),
    };
    let stream = CudaStream::new(ctx).map_err(|e| format!("create cudnn stream: {e}"))?;
    let sentinel = f32::from_bits(SENTINEL_BITS);

    for &shape in CUDNN_TEST_SHAPES {
        let dims = shape
            .validate()
            .map_err(|e| format!("cudnn test shape: {e}"))?;
        let input_host = cudnn_test_values(dims.input_elems, 7, 3);
        let filter_host = cudnn_test_values(dims.filter_elems, 11, 5);
        let d_input =
            DeviceBuffer::from_slice(ctx, &input_host).map_err(|e| format!("cudnn input: {e}"))?;
        let d_filter = DeviceBuffer::from_slice(ctx, &filter_host)
            .map_err(|e| format!("cudnn filter: {e}"))?;
        let mut d_output = DeviceBuffer::from_slice(ctx, &vec![sentinel; dims.output_elems])
            .map_err(|e| format!("cudnn output: {e}"))?;

        cudnn
            .conv2d_forward(&d_input, &d_filter, &mut d_output, shape, &stream)
            .map_err(|e| format!("cudnn conv2d {shape:?}: {e}"))?;
        stream.sync().map_err(|e| format!("sync cudnn: {e}"))?;
        let mut out_host = vec![0.0_f32; dims.output_elems];
        d_output
            .copy_to_slice(&mut out_host)
            .map_err(|e| format!("download cudnn: {e}"))?;

        let reference = cpu_conv2d_ref(&input_host, &filter_host, shape, dims);
        let mut max_rel = 0.0_f64;
        for (i, &actual) in out_host.iter().enumerate() {
            let expected = reference[i];
            assert_close(
                &format!(
                    "cudnn conv2d n={} c={} h={} w={} k={} fh={} fw={} idx={i}",
                    shape.n, shape.c, shape.h, shape.w, shape.k, shape.fh, shape.fw
                ),
                actual,
                expected,
                2e-4,
            )?;
            let rel = (f64::from(actual) - expected).abs() / expected.abs().max(1.0);
            if rel > max_rel {
                max_rel = rel;
            }
        }
        println!(
            "PASS cudnn n={} c={} h={} w={} k={} fh={} fw={} pad=({},{}) stride=({},{}) dilation=({},{}) out={}x{} max_rel={max_rel:.2e}",
            shape.n,
            shape.c,
            shape.h,
            shape.w,
            shape.k,
            shape.fh,
            shape.fw,
            shape.pad_h,
            shape.pad_w,
            shape.stride_h,
            shape.stride_w,
            shape.dilation_h,
            shape.dilation_w,
            dims.out_h,
            dims.out_w,
        );
    }
    Ok(())
}

fn time_gpu_op<F>(
    stream: &CudaStream,
    ev_start: &CudaEvent,
    ev_end: &CudaEvent,
    warmup: usize,
    iters: usize,
    label: &str,
    mut op: F,
) -> Result<f32, String>
where
    F: FnMut() -> Result<(), CudaError>,
{
    for _ in 0..warmup {
        op().map_err(|e| format!("warmup {label}: {e}"))?;
    }
    ev_start
        .record(stream)
        .map_err(|e| format!("start {label}: {e}"))?;
    for _ in 0..iters {
        op().map_err(|e| format!("bench {label}: {e}"))?;
    }
    ev_end
        .record(stream)
        .map_err(|e| format!("end {label}: {e}"))?;
    ev_end.sync().map_err(|e| format!("sync {label}: {e}"))?;
    CudaEvent::elapsed_ms(ev_start, ev_end).map_err(|e| format!("elapsed {label}: {e}"))
}

fn bench_target(ctx: &CudaContext, target: PtxTarget) -> Result<(), String> {
    let stream = CudaStream::new(ctx).map_err(|e| format!("create bench stream: {e}"))?;
    let ev_start = CudaEvent::new(ctx).map_err(|e| format!("create bench start: {e}"))?;
    let ev_end = CudaEvent::new(ctx).map_err(|e| format!("create bench end: {e}"))?;

    let mod_add = ctx
        .load_ptx(&KernelKind::VectorAdd.emit(target))
        .map_err(|e| format!("load vector_add ({}): {e}", target.arch))?;
    let mod_add_v4 = ctx
        .load_ptx(&KernelKind::VectorAddV4.emit(target))
        .map_err(|e| format!("load vector_add_v4 ({}): {e}", target.arch))?;
    let mod_reduce = ctx
        .load_ptx(&KernelKind::ReduceSumF32.emit(target))
        .map_err(|e| format!("load reduce_sum_f32 ({}): {e}", target.arch))?;
    let mod_reduce_v4 = ctx
        .load_ptx(&KernelKind::ReduceSumV4F32.emit(target))
        .map_err(|e| format!("load reduce_sum_v4_f32 ({}): {e}", target.arch))?;
    let mod_matmul = ctx
        .load_ptx(&KernelKind::MatmulTiledF32.emit(target))
        .map_err(|e| format!("load matmul_tiled_f32 ({}): {e}", target.arch))?;
    let mod_matmul_rt = ctx
        .load_ptx(&KernelKind::MatmulRegtiledF32.emit(target))
        .map_err(|e| format!("load matmul_regtiled_f32 ({}): {e}", target.arch))?;

    let fn_add = mod_add
        .function(KernelKind::VectorAdd.name())
        .map_err(|e| format!("lookup vector_add: {e}"))?;
    let fn_add_v4 = mod_add_v4
        .function(KernelKind::VectorAddV4.name())
        .map_err(|e| format!("lookup vector_add_v4: {e}"))?;
    let fn_reduce = mod_reduce
        .function(KernelKind::ReduceSumF32.name())
        .map_err(|e| format!("lookup reduce_sum_f32: {e}"))?;
    let fn_reduce_v4 = mod_reduce_v4
        .function(KernelKind::ReduceSumV4F32.name())
        .map_err(|e| format!("lookup reduce_sum_v4_f32: {e}"))?;
    let fn_matmul = mod_matmul
        .function(KernelKind::MatmulTiledF32.name())
        .map_err(|e| format!("lookup matmul_tiled_f32: {e}"))?;
    let fn_matmul_rt = mod_matmul_rt
        .function(KernelKind::MatmulRegtiledF32.name())
        .map_err(|e| format!("lookup matmul_regtiled_f32: {e}"))?;

    // 1. Bandwidth benchmarks at 16M (64 MiB/buf) and 64M (256 MiB/buf).
    let n_max = BENCH_BW_COUNT_64M as usize;
    let mut h_pin = PinnedBuffer::<f32>::alloc(ctx, BENCH_BW_COUNT_16M as usize)
        .map_err(|e| format!("alloc pin: {e}"))?;
    h_pin.as_mut_slice().fill(1.25_f32);
    let mut d_a = DeviceBuffer::<f32>::alloc(ctx, n_max).map_err(|e| format!("alloc a: {e}"))?;
    let mut d_b = DeviceBuffer::<f32>::alloc(ctx, n_max).map_err(|e| format!("alloc b: {e}"))?;
    let mut d_out =
        DeviceBuffer::<f32>::alloc(ctx, n_max).map_err(|e| format!("alloc out: {e}"))?;
    let mut d_partial = DeviceBuffer::<f32>::alloc(ctx, REDUCE_MAX_BLOCKS as usize)
        .map_err(|e| format!("alloc partial: {e}"))?;
    let seed = vec![1.25_f32; n_max];
    d_a.copy_from_slice(&seed)
        .map_err(|e| format!("seed d_a: {e}"))?;
    d_b.copy_from_slice(&seed)
        .map_err(|e| format!("seed d_b: {e}"))?;
    drop(seed);

    for (tag, count, iters) in [
        ("16M", BENCH_BW_COUNT_16M, BENCH_BW_ITERS_16M),
        ("64M", BENCH_BW_COUNT_64M, BENCH_BW_ITERS_64M),
    ] {
        let cfg_add = LaunchConfig::for_elementwise(count, DEFAULT_BLOCK_SIZE)
            .map_err(|e| format!("cfg add {tag}: {e}"))?;
        let cfg_v4 = LaunchConfig::for_elementwise_vec4_grid_stride(
            count,
            DEFAULT_BLOCK_SIZE,
            VEC4_GS_MAX_BLOCKS,
        )
        .map_err(|e| format!("cfg v4 {tag}: {e}"))?;
        let cfg_reduce = LaunchConfig::for_reduce_256(count, REDUCE_MAX_BLOCKS)
            .map_err(|e| format!("cfg reduce {tag}: {e}"))?;

        let add_bytes = (count as f64) * 3.0 * (std::mem::size_of::<f32>() as f64);
        let red_bytes = (count as f64) * (std::mem::size_of::<f32>() as f64);

        let add_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            BENCH_WARMUP,
            iters,
            "vector_add",
            || fn_add.launch_vector_add_on_stream(&d_a, &d_b, &mut d_out, cfg_add, &stream),
        )?;
        let add_gbps = add_bytes * (iters as f64) / (f64::from(add_ms) * 1e-3) / 1e9;

        let v4_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            BENCH_WARMUP,
            iters,
            "vector_add_v4",
            || {
                fn_add_v4.launch_vector_add_v4_grid_stride_on_stream(
                    &d_a, &d_b, &mut d_out, cfg_v4, &stream,
                )
            },
        )?;
        let v4_gbps = add_bytes * (iters as f64) / (f64::from(v4_ms) * 1e-3) / 1e9;

        let red_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            BENCH_WARMUP,
            iters,
            "reduce_sum_f32",
            || fn_reduce.launch_reduce_sum_f32_on_stream(&d_a, &mut d_partial, cfg_reduce, &stream),
        )?;
        let red_gbps = red_bytes * (iters as f64) / (f64::from(red_ms) * 1e-3) / 1e9;

        let red_v4_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            BENCH_WARMUP,
            iters,
            "reduce_sum_v4_f32",
            || {
                fn_reduce_v4.launch_reduce_sum_v4_f32_on_stream(
                    &d_a,
                    &mut d_partial,
                    cfg_reduce,
                    &stream,
                )
            },
        )?;
        let red_v4_gbps = red_bytes * (iters as f64) / (f64::from(red_v4_ms) * 1e-3) / 1e9;

        println!(
            "BENCH bw target={} ptx={} size={} ({}x) | add={:.1} GB/s ({:.3} ms) | add_v4={:.1} GB/s ({:.3} ms) | reduce={:.1} GB/s ({:.3} ms) | reduce_v4={:.1} GB/s ({:.3} ms)",
            target.arch,
            target.version,
            tag,
            iters,
            add_gbps,
            add_ms / (iters as f32),
            v4_gbps,
            v4_ms / (iters as f32),
            red_gbps,
            red_ms / (iters as f32),
            red_v4_gbps,
            red_v4_ms / (iters as f32),
        );
    }

    // 2. PinnedBuffer async H2D & D2H PCIe bandwidth (16M f32 = 64 MiB/transfer).
    let pcie_bytes = (BENCH_BW_COUNT_16M as f64) * (std::mem::size_of::<f32>() as f64);
    let mut d_pcie = DeviceBuffer::<f32>::alloc(ctx, BENCH_BW_COUNT_16M as usize)
        .map_err(|e| format!("pcie buf: {e}"))?;
    let h2d_ms = time_gpu_op(
        &stream,
        &ev_start,
        &ev_end,
        5,
        BENCH_PCIE_ITERS,
        "h2d",
        || h_pin.copy_to_device_async(&mut d_pcie, &stream),
    )?;
    let h2d_gbps = pcie_bytes * (BENCH_PCIE_ITERS as f64) / (f64::from(h2d_ms) * 1e-3) / 1e9;
    let d2h_ms = time_gpu_op(
        &stream,
        &ev_start,
        &ev_end,
        5,
        BENCH_PCIE_ITERS,
        "d2h",
        || h_pin.copy_from_device_async(&d_pcie, &stream),
    )?;
    let d2h_gbps = pcie_bytes * (BENCH_PCIE_ITERS as f64) / (f64::from(d2h_ms) * 1e-3) / 1e9;
    drop(d_pcie);
    drop(h_pin);
    drop(d_a);
    drop(d_b);
    drop(d_out);
    drop(d_partial);

    // 3. Matrix multiply benchmarks: tiled (1024^3), regtiled (1024^3..4096^3),
    //    and pure PTX TF32 Tensor Cores (1024^3..6144^3, sm_80+ only).
    let max_dim = if target.arch != "sm_70" {
        6144usize
    } else {
        4096usize
    };
    let mm_init = vec![0.5_f32; max_dim * max_dim];
    let d_ma = DeviceBuffer::from_slice(ctx, &mm_init).map_err(|e| format!("alloc ma: {e}"))?;
    let d_mb = DeviceBuffer::from_slice(ctx, &mm_init).map_err(|e| format!("alloc mb: {e}"))?;
    drop(mm_init);
    let mut d_mc =
        DeviceBuffer::<f32>::alloc(ctx, max_dim * max_dim).map_err(|e| format!("alloc mc: {e}"))?;

    let dims_1024 = MatmulDims::new(1024, 1024, 1024);
    let tiled_ms = time_gpu_op(
        &stream,
        &ev_start,
        &ev_end,
        5,
        BENCH_MATMUL_ITERS_1024,
        "matmul_tiled_1024",
        || fn_matmul.launch_matmul_tiled_f32_on_stream(&d_ma, &d_mb, &mut d_mc, dims_1024, &stream),
    )?;
    let tiled_tflops = 2.0 * 1024.0_f64.powi(3) * (BENCH_MATMUL_ITERS_1024 as f64)
        / (f64::from(tiled_ms) * 1e-3)
        / 1e12;
    let mut rt_parts = Vec::new();
    for (dim, iters) in [
        (1024u32, BENCH_MATMUL_ITERS_1024),
        (2048u32, BENCH_MATMUL_ITERS_2048),
        (4096u32, BENCH_MATMUL_ITERS_4096),
    ] {
        let dims = MatmulDims::new(dim, dim, dim);
        let ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            5,
            iters,
            "matmul_regtiled",
            || {
                fn_matmul_rt
                    .launch_matmul_regtiled_f32_on_stream(&d_ma, &d_mb, &mut d_mc, dims, &stream)
            },
        )?;
        let tflops = 2.0 * (dim as f64).powi(3) * (iters as f64) / (f64::from(ms) * 1e-3) / 1e12;
        rt_parts.push(format!(
            "regtiled({dim}^3,{iters}x)={tflops:.2} TFLOPS ({:.3} ms)",
            ms / (iters as f32)
        ));
    }
    if target.arch != "sm_70" {
        let mod_tc = ctx
            .load_ptx(&KernelKind::MatmulTf32Tc.emit(target))
            .map_err(|e| format!("load bench matmul_tf32_tc ({}): {e}", target.arch))?;
        let fn_tc = mod_tc
            .function(KernelKind::MatmulTf32Tc.name())
            .map_err(|e| format!("lookup bench matmul_tf32_tc: {e}"))?;
        let mut tc_parts = Vec::new();
        for (dim, iters) in [
            (1024u32, BENCH_MATMUL_ITERS_1024),
            (2048u32, BENCH_MATMUL_ITERS_2048),
            (4096u32, BENCH_MATMUL_ITERS_4096),
            (6144u32, BENCH_MATMUL_ITERS_6144),
        ] {
            let dims = MatmulDims::new(dim, dim, dim);
            let ms = time_gpu_op(
                &stream,
                &ev_start,
                &ev_end,
                5,
                iters,
                "matmul_tf32_tc",
                || fn_tc.launch_matmul_tf32_tc_on_stream(&d_ma, &d_mb, &mut d_mc, dims, &stream),
            )?;
            let tflops =
                2.0 * (dim as f64).powi(3) * (iters as f64) / (f64::from(ms) * 1e-3) / 1e12;
            tc_parts.push(format!(
                "tf32_tc({dim}^3,{iters}x)={tflops:.2} TFLOPS ({:.3} ms)",
                ms / (iters as f32)
            ));
        }
        println!(
            "BENCH tc target={} ptx={} | {}",
            target.arch,
            target.version,
            tc_parts.join(" | ")
        );
    }
    println!(
        "BENCH mm target={} ptx={} | tiled(1024^3,{}x)={:.2} TFLOPS ({:.3} ms) | {} | pcie_h2d(64MiB,{}x)={:.1} GB/s | pcie_d2h(64MiB,{}x)={:.1} GB/s",
        target.arch,
        target.version,
        BENCH_MATMUL_ITERS_1024,
        tiled_tflops,
        tiled_ms / (BENCH_MATMUL_ITERS_1024 as f32),
        rt_parts.join(" | "),
        BENCH_PCIE_ITERS,
        h2d_gbps,
        BENCH_PCIE_ITERS,
        d2h_gbps,
    );
    Ok(())
}

fn bench_cublas(ctx: &CudaContext) -> Result<(), String> {
    let cublas = match CublasHandle::new(ctx) {
        Ok(h) => h,
        Err(CudaError::DriverUnavailable(reason)) => {
            println!("SKIP cuBLAS bench: {reason}");
            return Ok(());
        }
        Err(err) => return Err(format!("init cuBLAS bench: {err}")),
    };
    let stream = CudaStream::new(ctx).map_err(|e| format!("create cb bench stream: {e}"))?;
    let ev_start = CudaEvent::new(ctx).map_err(|e| format!("create cb bench start: {e}"))?;
    let ev_end = CudaEvent::new(ctx).map_err(|e| format!("create cb bench end: {e}"))?;

    let max_dim = 4096usize;
    let mm_init = vec![0.5_f32; max_dim * max_dim];
    let d_ma = DeviceBuffer::from_slice(ctx, &mm_init).map_err(|e| format!("cb bench ma: {e}"))?;
    let d_mb = DeviceBuffer::from_slice(ctx, &mm_init).map_err(|e| format!("cb bench mb: {e}"))?;
    drop(mm_init);
    let mut d_mc = DeviceBuffer::<f32>::alloc(ctx, max_dim * max_dim)
        .map_err(|e| format!("cb bench mc: {e}"))?;

    let h_half = vec![f32_to_f16_bits(0.5_f32); max_dim * max_dim];
    let d_ma16 =
        DeviceBuffer::from_slice(ctx, &h_half).map_err(|e| format!("cb bench ma16: {e}"))?;
    let d_mb16 =
        DeviceBuffer::from_slice(ctx, &h_half).map_err(|e| format!("cb bench mb16: {e}"))?;
    drop(h_half);
    let mut d_mc16 = DeviceBuffer::<u16>::alloc(ctx, max_dim * max_dim)
        .map_err(|e| format!("cb bench mc16: {e}"))?;

    for (dim, iters) in [
        (2048u32, BENCH_MATMUL_ITERS_2048),
        (4096u32, BENCH_MATMUL_ITERS_4096),
    ] {
        let dims = MatmulDims::new(dim, dim, dim);
        let fp32_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            5,
            iters,
            "cublas_sgemm_f32",
            || cublas.sgemm_f32(&d_ma, &d_mb, &mut d_mc, dims, &stream),
        )?;
        let fp32_tflops =
            2.0 * (dim as f64).powi(3) * (iters as f64) / (f64::from(fp32_ms) * 1e-3) / 1e12;

        let tf32_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            5,
            iters,
            "cublas_tf32_tc",
            || cublas.gemm_tf32(&d_ma, &d_mb, &mut d_mc, dims, &stream),
        )?;
        let tf32_tflops =
            2.0 * (dim as f64).powi(3) * (iters as f64) / (f64::from(tf32_ms) * 1e-3) / 1e12;

        let f16_32_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            5,
            iters,
            "cublas_f16_f32accum",
            || cublas.gemm_f16_f32accum(&d_ma16, &d_mb16, &mut d_mc, dims, &stream),
        )?;
        let f16_32_tflops =
            2.0 * (dim as f64).powi(3) * (iters as f64) / (f64::from(f16_32_ms) * 1e-3) / 1e12;

        let f16_ms = time_gpu_op(
            &stream,
            &ev_start,
            &ev_end,
            5,
            iters,
            "cublas_f16_tc",
            || cublas.gemm_f16(&d_ma16, &d_mb16, &mut d_mc16, dims, &stream),
        )?;
        let f16_tflops =
            2.0 * (dim as f64).powi(3) * (iters as f64) / (f64::from(f16_ms) * 1e-3) / 1e12;

        println!(
            "BENCH cublas {dim}^3 ({iters}x) | sgemm_f32={fp32_tflops:.2} TFLOPS ({:.3} ms) | tf32_tc={tf32_tflops:.2} TFLOPS ({:.3} ms) | f16_f32accum={f16_32_tflops:.2} TFLOPS ({:.3} ms) | f16_tc={f16_tflops:.2} TFLOPS ({:.3} ms)",
            fp32_ms / (iters as f32),
            tf32_ms / (iters as f32),
            f16_32_ms / (iters as f32),
            f16_ms / (iters as f32),
        );
    }
    Ok(())
}

fn run_tests(require_gpu: bool, bench: bool) -> ExitCode {
    let ctx = match CudaContext::new(0) {
        Ok(ctx) => ctx,
        Err(CudaError::DriverUnavailable(reason)) => {
            if require_gpu {
                eprintln!("FAIL: CUDA GPU required, but driver unavailable: {reason}");
                return ExitCode::FAILURE;
            }
            println!("SKIP: CUDA driver unavailable ({reason})");
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            if require_gpu {
                eprintln!("FAIL: failed to initialize CUDA device 0: {err}");
                return ExitCode::FAILURE;
            }
            println!("SKIP: could not initialize CUDA device 0 ({err})");
            return ExitCode::SUCCESS;
        }
    };

    let (major, minor) = ctx.compute_capability();
    println!("GPU: {} (sm_{}{})", ctx.device_name(), major, minor);

    let mut targets = vec![TARGET_SM_70];
    if major >= 8 {
        targets.push(TARGET_SM_80);
    }
    if major >= 12 {
        targets.push(TARGET_SM_120);
    }

    for target in targets {
        if let Err(err) = verify_target(&ctx, target) {
            eprintln!("FAIL: {err}");
            return ExitCode::FAILURE;
        }
        if bench {
            if let Err(err) = bench_target(&ctx, target) {
                eprintln!("FAIL: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Err(err) = verify_cublas(&ctx) {
        eprintln!("FAIL: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = verify_cudnn(&ctx) {
        eprintln!("FAIL: {err}");
        return ExitCode::FAILURE;
    }
    if bench {
        if let Err(err) = bench_cublas(&ctx) {
            eprintln!("FAIL: {err}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    match parse_args() {
        Ok(Mode::Help) => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        Ok(Mode::EmitPtx { kernel, target }) => {
            print!("{}", kernel.emit(target));
            ExitCode::SUCCESS
        }
        Ok(Mode::RunTests { require_gpu, bench }) => run_tests(require_gpu, bench),
        Err(err) => {
            eprintln!("error: {err}\n{}", usage());
            ExitCode::FAILURE
        }
    }
}
