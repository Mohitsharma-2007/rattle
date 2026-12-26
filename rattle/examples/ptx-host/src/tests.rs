// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Pure unit tests for PTX emission and launch validation (no GPU required),
//! plus an opt-in hardware smoke test marked `#[ignore]`.

use crate::cublas::{f16_bits_to_f32, f32_to_f16_bits};
use crate::cuda_driver::CudaError;
use crate::cudnn::{cudnn_status_name, Conv2dError, Conv2dShape};
use crate::launch::{
    checked_byte_len, overflow_safe_blocks, validate_launch, validate_launch_unary,
    validate_launch_vec4, validate_launch_vec4_grid_stride, validate_matmul, validate_matmul_elem,
    validate_reduce_256, validate_reduce_v4_256, validate_vec4_alignment, vec4_thread_count,
    vec8_thread_count, DeviceSliceSpec, Dim3, LaunchConfig, LaunchError, DEFAULT_BLOCK_SIZE,
    MATMUL_REGTILED_BLOCK, MATMUL_REGTILED_BM, MATMUL_REGTILED_BN, MATMUL_TF32_BLOCK,
    MATMUL_TF32_BM, MATMUL_TF32_BN, MATMUL_TILE_SIZE, MAX_GRID_X, MAX_GRID_YZ,
    MAX_THREADS_PER_BLOCK, REDUCE_BLOCK_SIZE,
};
use crate::ptx::{
    emit_matmul_regtiled_f32, emit_matmul_tf32_tc, emit_matmul_tiled_f32, emit_reduce_sum_f32,
    emit_reduce_sum_v4_f32, emit_vector_add, emit_vector_add_v4, emit_vector_axpy,
    emit_vector_scale, to_c_string, KernelKind, PtxTarget, TARGET_SM_120, TARGET_SM_70,
    TARGET_SM_80,
};

fn assert_common_ptx_structure(src: &str, target: PtxTarget, entry: &str, expected_cvtas: usize) {
    assert!(src.contains(&format!(".version {}", target.version)));
    assert!(src.contains(&format!(".target {}", target.arch)));
    assert!(src.contains(".address_size 64"));
    assert!(src.contains(&format!(".visible .entry {entry}(")));
    assert!(src.contains(".param .u64"));
    assert!(src.contains(".param .u32 param_count"));
    assert!(src.contains("mad.lo.u32"));
    assert!(src.contains("mul.wide.u32"));
    assert!(src.contains("setp.ge.u32 %p0, %r3, %r4;"));
    assert!(src.contains("@%p0 bra done;"));
    assert!(src.contains("ld.global.f32"));
    assert!(src.contains("st.global.f32"));
    assert!(src.contains("done:\n\tret;"));
    assert_eq!(src.matches("cvta.to.global.u64").count(), expected_cvtas);

    let opens = src.matches('{').count();
    let closes = src.matches('}').count();
    assert_eq!(opens, 1, "expected exactly one kernel body opening brace");
    assert_eq!(opens, closes, "PTX braces must be balanced");
    assert!(to_c_string(src).is_ok(), "PTX must have no interior NULs");
}

#[test]
fn ptx_vector_add_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_vector_add(target);
        assert!(src.len() <= 896, "vector_add exceeded pre-sized capacity");
        assert_common_ptx_structure(&src, target, "vector_add", 3);
        assert!(src.contains(".param .u64 param_a,"));
        assert!(src.contains(".param .u64 param_b,"));
        assert!(src.contains(".param .u64 param_out,"));
        assert!(src.contains("add.rn.f32"));
    }
}

#[test]
fn ptx_vector_scale_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_vector_scale(target);
        assert!(src.len() <= 832, "vector_scale exceeded pre-sized capacity");
        assert_common_ptx_structure(&src, target, "vector_scale", 2);
        assert!(src.contains(".param .u64 param_a,"));
        assert!(src.contains(".param .u64 param_out,"));
        assert!(src.contains(".param .f32 param_alpha,"));
        assert!(src.contains("mul.rn.f32"));
    }
}

#[test]
fn ptx_vector_axpy_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_vector_axpy(target);
        assert!(src.len() <= 960, "vector_axpy exceeded pre-sized capacity");
        assert_common_ptx_structure(&src, target, "vector_axpy", 3);
        assert!(src.contains(".param .u64 param_a,"));
        assert!(src.contains(".param .u64 param_b,"));
        assert!(src.contains(".param .u64 param_out,"));
        assert!(src.contains(".param .f32 param_alpha,"));
        assert!(src.contains("fma.rn.f32"));
    }
}

fn assert_ptx_envelope(
    src: &str,
    target: PtxTarget,
    entry: &str,
    expected_cvtas: usize,
    expected_opens: usize,
) {
    assert!(src.contains(&format!(".version {}", target.version)));
    assert!(src.contains(&format!(".target {}", target.arch)));
    assert!(src.contains(".address_size 64"));
    assert!(src.contains(&format!(".visible .entry {entry}(")));
    assert!(src.contains(".param .u64"));
    assert_eq!(src.matches("cvta.to.global.u64").count(), expected_cvtas);

    let opens = src.matches('{').count();
    let closes = src.matches('}').count();
    assert_eq!(opens, expected_opens, "unexpected opening brace count");
    assert_eq!(opens, closes, "PTX braces must be balanced");
    assert!(to_c_string(src).is_ok(), "PTX must have no interior NULs");

    // Ensure all `.param .u64` declarations precede any `.param .u32` / `.param .f32`.
    let sig_start = src.find(".visible .entry").expect("entry signature");
    let sig_end = src.find('{').expect("body brace");
    let sig = &src[sig_start..sig_end];
    let last_u64 = sig.rfind(".param .u64").expect("at least one u64 param");
    for scalar in [".param .u32", ".param .f32"] {
        if let Some(first_scalar) = sig.find(scalar) {
            assert!(
                last_u64 < first_scalar,
                "{entry}: pointer params must precede scalar params"
            );
        }
    }
}

#[test]
fn ptx_vector_add_v4_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_vector_add_v4(target);
        assert!(
            src.len() <= 4096 && src.capacity() == 4096,
            "vector_add_v4 len={} cap={}",
            src.len(),
            src.capacity()
        );
        // 1 kernel body brace + 12 loop4 v4 ops + 3 rem_v4 v4 ops.
        assert_ptx_envelope(&src, target, "vector_add_v4", 3, 16);
        assert!(src.contains("ld.global.v4.f32"));
        assert!(src.contains("st.global.v4.f32"));
        assert!(src.contains("mad.wide.u32"));
        assert!(src.contains("mul.wide.u32"));
        assert!(src.contains("add.rn.f32"));
        assert!(src.contains("loop4:"));
        assert!(src.contains("rem_v4:"));
        assert!(src.contains("tail:"));
        assert!(src.contains("tail_loop:"));
        assert!(src.contains("done:\n\tret;"));
    }
}

#[test]
fn ptx_reduce_sum_f32_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_reduce_sum_f32(target);
        assert!(
            src.len() <= 2560 && src.capacity() == 2560,
            "reduce_sum_f32 len={} cap={}",
            src.len(),
            src.capacity()
        );
        assert_ptx_envelope(&src, target, "reduce_sum_f32", 2, 1);
        assert!(src.contains(".shared .align 4 .b8 smem[32];"));
        assert!(src.contains("mad.wide.u32"));
        assert_eq!(src.matches("shfl.sync.bfly.b32").count(), 8);
        assert_eq!(src.matches("0xffffffff").count(), 8);
        assert_eq!(src.matches("bar.sync 0;").count(), 1);
        assert!(src.contains("add.rn.f32"));
        assert!(src.contains("done:\n\tret;"));
    }
}

#[test]
fn ptx_matmul_tiled_f32_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_matmul_tiled_f32(target);
        assert!(
            src.len() <= 4096 && src.capacity() == 4096,
            "matmul_tiled_f32 len={} cap={}",
            src.len(),
            src.capacity()
        );
        assert_ptx_envelope(&src, target, "matmul_tiled_f32", 3, 1);
        assert!(src.contains(".shared .align 4 .b8 smem_a[1024];"));
        assert!(src.contains(".shared .align 4 .b8 smem_b[1024];"));
        assert_eq!(src.matches("bar.sync 0;").count(), 2);
        assert_eq!(src.matches("fma.rn.f32").count(), 16);
        assert!(src.contains("mul.wide.u32"));
        assert!(src.contains("done:\n\tret;"));
    }
}

#[test]
fn ptx_reduce_sum_v4_f32_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_reduce_sum_v4_f32(target);
        assert!(
            src.len() <= 3072 && src.capacity() == 3072,
            "reduce_sum_v4_f32 len={} cap={}",
            src.len(),
            src.capacity()
        );
        // 1 kernel body brace + 1 v4 register operand list.
        assert_ptx_envelope(&src, target, "reduce_sum_v4_f32", 2, 2);
        assert!(src.contains(".maxntid 256, 1, 1"));
        assert!(src.contains(".shared .align 4 .b8 smem[32];"));
        assert!(src.contains("ld.global.v4.f32"));
        assert!(src.contains("mad.wide.u32"));
        assert_eq!(src.matches("shfl.sync.bfly.b32").count(), 8);
        assert_eq!(src.matches("0xffffffff").count(), 8);
        assert_eq!(src.matches("bar.sync 0;").count(), 1);
        assert!(src.contains("done:\n\tret;"));
    }
}

#[test]
fn ptx_matmul_regtiled_f32_targets() {
    for target in [TARGET_SM_70, TARGET_SM_120] {
        let src = emit_matmul_regtiled_f32(target);
        assert!(
            src.len() <= 90_112 && src.capacity() == 90_112,
            "matmul_regtiled_f32 len={} cap={}",
            src.len(),
            src.capacity()
        );
        // 1 body + 6 v4_fast + 32 v4_fast_compute + 6 v4_edge + 32 v4_edge_compute + 32 scalar_compute + 16 epilogue.
        assert_ptx_envelope(&src, target, "matmul_regtiled_f32", 3, 125);
        assert!(src.contains(".maxntid 256, 1, 1"));
        assert!(src.contains(".shared .align 16 .b8 smem_a[8448];"));
        assert!(src.contains(".shared .align 16 .b8 smem_b[8448];"));
        assert!(src.contains("v4_fast_loop:"));
        assert!(src.contains("ld.global.v4.f32"));
        assert!(src.contains("st.shared.v4.f32"));
        assert!(src.contains("st.global.v4.f32"));
        assert!(src.contains("scalar_path:"));
        assert!(src.contains("store_scalar:"));
        assert_eq!(src.matches("ld.shared.v4.f32").count(), 96);
        assert_eq!(src.matches("bar.sync 0;").count(), 6);
        assert_eq!(src.matches("fma.rn.f32").count(), 1536);
        assert!(src.contains("mul.wide.u32"));
        assert!(src.contains("done:\n\tret;"));
    }
}

#[test]
fn ptx_matmul_tf32_tc_targets() {
    for target in [TARGET_SM_80, TARGET_SM_120] {
        let src = emit_matmul_tf32_tc(target);
        assert!(
            src.len() <= 57_344 && src.capacity() == 57_344,
            "matmul_tf32_tc len={} cap={}",
            src.len(),
            src.capacity()
        );
        // 1 body + 64 mma.sync (32 fast + 32 scalar, 4 operand lists each = 256) + 32 v2 epilogue stores.
        assert_ptx_envelope(&src, target, "matmul_tf32_tc", 3, 289);
        assert!(src.contains(".maxntid 128, 1, 1"));
        assert!(src.contains(".shared .align 16 .b8 smem_a[20480];"));
        assert!(src.contains(".shared .align 16 .b8 smem_b[9216];"));
        assert!(src.contains("cp.async.cg.shared.global"));
        assert!(src.contains("cp.async.commit_group;"));
        assert!(src.contains("cp.async.wait_group 0;"));
        assert!(src.contains("cvt.rna.tf32.f32"));
        assert_eq!(
            src.matches("mma.sync.aligned.m16n8k8.row.col.f32.tf32.tf32.f32")
                .count(),
            64
        );
        assert!(src.contains("st.global.v2.f32"));
        assert!(src.contains("tc_scalar_path:"));
        assert!(src.contains("tc_store_scalar:"));
        assert!(src.contains("done:\n\tret;"));
    }
}

#[test]
fn ptx_target_and_kernel_parsing() {
    assert_eq!(PtxTarget::default(), TARGET_SM_70);
    assert_eq!(PtxTarget::from_arch("sm_70"), Some(TARGET_SM_70));
    assert_eq!(PtxTarget::from_arch("sm_80"), Some(TARGET_SM_80));
    assert_eq!(PtxTarget::from_arch("sm_120"), Some(TARGET_SM_120));
    assert_eq!(PtxTarget::from_arch("sm_50"), None);

    assert_eq!(KernelKind::parse("vector_add"), Some(KernelKind::VectorAdd));
    assert_eq!(
        KernelKind::parse("vector_add_v4"),
        Some(KernelKind::VectorAddV4)
    );
    assert_eq!(
        KernelKind::parse("vector_scale"),
        Some(KernelKind::VectorScale)
    );
    assert_eq!(
        KernelKind::parse("vector_axpy"),
        Some(KernelKind::VectorAxpy)
    );
    assert_eq!(
        KernelKind::parse("reduce_sum_f32"),
        Some(KernelKind::ReduceSumF32)
    );
    assert_eq!(
        KernelKind::parse("reduce_sum_v4_f32"),
        Some(KernelKind::ReduceSumV4F32)
    );
    assert_eq!(
        KernelKind::parse("matmul_tiled_f32"),
        Some(KernelKind::MatmulTiledF32)
    );
    assert_eq!(
        KernelKind::parse("matmul_regtiled_f32"),
        Some(KernelKind::MatmulRegtiledF32)
    );
    assert_eq!(
        KernelKind::parse("matmul_tf32_tc"),
        Some(KernelKind::MatmulTf32Tc)
    );
    assert_eq!(KernelKind::parse("unknown"), None);
    assert_eq!(
        KernelKind::VectorAxpy.emit(TARGET_SM_120),
        emit_vector_axpy(TARGET_SM_120)
    );
    assert_eq!(
        KernelKind::VectorAddV4.emit(TARGET_SM_120),
        emit_vector_add_v4(TARGET_SM_120)
    );
    assert_eq!(
        KernelKind::ReduceSumF32.emit(TARGET_SM_70),
        emit_reduce_sum_f32(TARGET_SM_70)
    );
    assert_eq!(
        KernelKind::ReduceSumV4F32.emit(TARGET_SM_120),
        emit_reduce_sum_v4_f32(TARGET_SM_120)
    );
    assert_eq!(
        KernelKind::MatmulTiledF32.emit(TARGET_SM_120),
        emit_matmul_tiled_f32(TARGET_SM_120)
    );
    assert_eq!(
        KernelKind::MatmulRegtiledF32.emit(TARGET_SM_120),
        emit_matmul_regtiled_f32(TARGET_SM_120)
    );
    assert_eq!(
        KernelKind::MatmulTf32Tc.emit(TARGET_SM_80),
        emit_matmul_tf32_tc(TARGET_SM_80)
    );
    assert_eq!(
        KernelKind::MatmulTf32Tc.emit(TARGET_SM_120),
        emit_matmul_tf32_tc(TARGET_SM_120)
    );
}

#[test]
fn overflow_safe_blocks_edges() {
    assert_eq!(overflow_safe_blocks(0, DEFAULT_BLOCK_SIZE), Ok(0));
    assert_eq!(overflow_safe_blocks(1, DEFAULT_BLOCK_SIZE), Ok(1));
    assert_eq!(overflow_safe_blocks(255, DEFAULT_BLOCK_SIZE), Ok(1));
    assert_eq!(overflow_safe_blocks(256, DEFAULT_BLOCK_SIZE), Ok(1));
    assert_eq!(overflow_safe_blocks(257, DEFAULT_BLOCK_SIZE), Ok(2));
    assert_eq!(
        overflow_safe_blocks(u32::MAX, DEFAULT_BLOCK_SIZE),
        Ok(16_777_216)
    );
    assert_eq!(
        overflow_safe_blocks(u32::MAX - 1, DEFAULT_BLOCK_SIZE),
        Ok(16_777_216)
    );
    assert_eq!(overflow_safe_blocks(u32::MAX, 1), Ok(u32::MAX));
    assert_eq!(overflow_safe_blocks(0, 1), Ok(0));
    assert_eq!(overflow_safe_blocks(10, 0), Err(LaunchError::ZeroBlockDim));
}

#[test]
fn launch_validation_cases() {
    let valid = validate_launch(Dim3::linear(2), Dim3::linear(256), 300, 300, 300, 300);
    assert_eq!(
        valid,
        Ok(LaunchConfig {
            grid: Dim3::linear(2),
            block: Dim3::linear(256),
            count: 300,
        })
    );

    assert_eq!(
        validate_launch(Dim3::linear(2), Dim3::linear(256), 300, 299, 300, 300),
        Err(LaunchError::CountOutOfBounds {
            buffer: "a",
            count: 300,
            len: 299,
        })
    );
    assert_eq!(
        validate_launch(Dim3::linear(2), Dim3::linear(256), 300, 300, 10, 300),
        Err(LaunchError::CountOutOfBounds {
            buffer: "b",
            count: 300,
            len: 10,
        })
    );
    assert_eq!(
        validate_launch(Dim3::linear(2), Dim3::linear(256), 300, 300, 300, 256),
        Err(LaunchError::CountOutOfBounds {
            buffer: "out",
            count: 300,
            len: 256,
        })
    );
    assert_eq!(
        validate_launch_unary(Dim3::linear(1), Dim3::linear(256), 128, 128, 127),
        Err(LaunchError::CountOutOfBounds {
            buffer: "out",
            count: 128,
            len: 127,
        })
    );

    assert_eq!(
        validate_launch(Dim3::linear(1), Dim3::new(0, 1, 1), 1, 1, 1, 1),
        Err(LaunchError::ZeroBlockDim)
    );
    assert_eq!(
        validate_launch(Dim3::new(1, 0, 1), Dim3::linear(256), 1, 1, 1, 1),
        Err(LaunchError::ZeroGridDim)
    );
    assert_eq!(
        validate_launch(
            Dim3::linear(1),
            Dim3::linear(MAX_THREADS_PER_BLOCK + 1),
            1,
            1,
            1,
            1
        ),
        Err(LaunchError::BlockTooLarge {
            threads: MAX_THREADS_PER_BLOCK + 1,
            max: MAX_THREADS_PER_BLOCK,
        })
    );
    assert_eq!(
        validate_launch(Dim3::linear(1), Dim3::new(32, 32, 2), 1, 1, 1, 1),
        Err(LaunchError::BlockTooLarge {
            threads: 2048,
            max: MAX_THREADS_PER_BLOCK,
        })
    );
    assert_eq!(
        validate_launch(Dim3::linear(MAX_GRID_X + 1), Dim3::linear(1), 1, 1, 1, 1),
        Err(LaunchError::GridDimOutOfRange {
            axis: "x",
            value: MAX_GRID_X + 1,
            max: MAX_GRID_X,
        })
    );
    assert_eq!(
        validate_launch(
            Dim3::new(1, MAX_GRID_YZ + 1, 1),
            Dim3::linear(1),
            1,
            1,
            1,
            1
        ),
        Err(LaunchError::GridDimOutOfRange {
            axis: "y",
            value: MAX_GRID_YZ + 1,
            max: MAX_GRID_YZ,
        })
    );
    assert_eq!(
        validate_launch(Dim3::linear(1), Dim3::linear(256), 257, 257, 257, 257),
        Err(LaunchError::GridTooSmall {
            capacity: 256,
            count: 257,
        })
    );
}

#[test]
fn byte_size_overflow_and_elementwise_helper() {
    assert_eq!(
        checked_byte_len(usize::MAX, 4),
        Err(LaunchError::ByteSizeOverflow {
            len: usize::MAX,
            elem_size: 4,
        })
    );
    assert_eq!(
        DeviceSliceSpec::binary(usize::MAX, 1, 1).validate(0),
        Err(LaunchError::ByteSizeOverflow {
            len: usize::MAX,
            elem_size: 4,
        })
    );

    let noop = LaunchConfig::for_elementwise(0, DEFAULT_BLOCK_SIZE).expect("valid noop");
    assert!(noop.is_noop());
    assert_eq!(noop.grid, Dim3::linear(0));

    assert_eq!(
        LaunchConfig::for_elementwise(u32::MAX, 1),
        Err(LaunchError::GridDimOutOfRange {
            axis: "x",
            value: u32::MAX,
            max: MAX_GRID_X,
        })
    );
}

#[test]
fn vec4_reduce_matmul_and_alignment_validation() {
    // vec4 thread count and launch validation
    assert_eq!(vec4_thread_count(0), 0);
    assert_eq!(vec4_thread_count(1), 1);
    assert_eq!(vec4_thread_count(4), 1);
    assert_eq!(vec4_thread_count(5), 2);
    assert_eq!(vec4_thread_count(u32::MAX), 0x4000_0002);

    let v4_cfg =
        LaunchConfig::for_elementwise_vec4(257, DEFAULT_BLOCK_SIZE).expect("valid vec4 config");
    assert_eq!(v4_cfg.grid, Dim3::linear(1));
    assert_eq!(v4_cfg.count, 257);
    assert_eq!(validate_launch_vec4(v4_cfg, 257, 257, 257), Ok(()));
    assert_eq!(
        validate_launch_vec4(
            LaunchConfig {
                grid: Dim3::linear(1),
                block: Dim3::linear(64),
                count: 257,
            },
            257,
            257,
            257
        ),
        Err(LaunchError::GridTooSmall {
            capacity: 64,
            count: 65,
        })
    );

    assert_eq!(validate_vec4_alignment(0, 16, 256), Ok(()));
    assert_eq!(
        validate_vec4_alignment(4, 16, 32),
        Err(LaunchError::UnalignedPointer {
            buffer: "a",
            ptr: 4,
            align: 16,
        })
    );
    assert_eq!(
        validate_vec4_alignment(0, 24, 32),
        Err(LaunchError::UnalignedPointer {
            buffer: "b",
            ptr: 24,
            align: 16,
        })
    );
    assert_eq!(
        validate_vec4_alignment(0, 16, 34),
        Err(LaunchError::UnalignedPointer {
            buffer: "out",
            ptr: 34,
            align: 16,
        })
    );

    // reduce_sum_f32 validation
    let r_noop = LaunchConfig::for_reduce_256(0, 1024).expect("valid noop reduce");
    assert!(r_noop.is_noop());
    assert_eq!(r_noop.grid, Dim3::linear(0));
    assert_eq!(validate_reduce_256(r_noop, 0, 0), Ok(()));

    let r_cap = LaunchConfig::for_reduce_256(u32::MAX, 512).expect("capped grid-stride reduce");
    assert_eq!(r_cap.grid, Dim3::linear(512));
    assert_eq!(r_cap.block, Dim3::linear(REDUCE_BLOCK_SIZE));

    assert_eq!(
        LaunchConfig::for_reduce_256(10, 0),
        Err(LaunchError::ZeroGridDim)
    );
    assert_eq!(
        validate_reduce_256(
            LaunchConfig {
                grid: Dim3::linear(1),
                block: Dim3::linear(128),
                count: 100,
            },
            100,
            1
        ),
        Err(LaunchError::InvalidBlockSize {
            expected: 256,
            actual: 128,
        })
    );
    assert_eq!(
        validate_reduce_256(r_cap, u32::MAX as usize, 511),
        Err(LaunchError::BufferTooSmall {
            buffer: "partial_out",
            required: 512,
            len: 511,
        })
    );
    assert_eq!(
        validate_reduce_256(
            LaunchConfig {
                grid: Dim3::new(1, 2, 1),
                block: Dim3::linear(256),
                count: 10,
            },
            10,
            2
        ),
        Err(LaunchError::GridDimOutOfRange {
            axis: "y",
            value: 2,
            max: 1,
        })
    );

    // matmul_tiled_f32 validation
    let mm_noop = LaunchConfig::for_matmul_2d(0, 19, MATMUL_TILE_SIZE).expect("valid noop matmul");
    assert!(mm_noop.is_noop());
    assert_eq!(mm_noop.grid, Dim3::new(0, 0, 1));

    let mm_odd = LaunchConfig::for_matmul_2d(17, 19, MATMUL_TILE_SIZE).expect("valid odd matmul");
    assert_eq!(mm_odd.grid, Dim3::new(2, 2, 1));
    assert_eq!(mm_odd.block, Dim3::new(16, 16, 1));
    assert_eq!(
        validate_matmul(17, 19, 23, 17 * 23, 23 * 19, 17 * 19),
        Ok(())
    );
    assert_eq!(validate_matmul(17, 19, 0, 0, 0, 17 * 19), Ok(()));
    assert_eq!(
        validate_matmul(17, 19, 23, 17 * 23 - 1, 23 * 19, 17 * 19),
        Err(LaunchError::BufferTooSmall {
            buffer: "a",
            required: 17 * 23,
            len: 17 * 23 - 1,
        })
    );
    assert_eq!(
        validate_matmul(17, 19, 23, 17 * 23, 23 * 19 - 1, 17 * 19),
        Err(LaunchError::BufferTooSmall {
            buffer: "b",
            required: 23 * 19,
            len: 23 * 19 - 1,
        })
    );
    assert_eq!(
        validate_matmul(17, 19, 23, 17 * 23, 23 * 19, 17 * 19 - 1),
        Err(LaunchError::BufferTooSmall {
            buffer: "c",
            required: 17 * 19,
            len: 17 * 19 - 1,
        })
    );
    // On 64-bit targets `u32::MAX * u32::MAX` fits in `usize`, so multiplying by `size_of::<f32>()`
    // overflows bytes; on 32-bit targets `checked_mul` rejects element count first.
    let overflow_err = validate_matmul(u32::MAX, 1, u32::MAX, 0, 0, 0);
    #[cfg(target_pointer_width = "64")]
    assert_eq!(
        overflow_err,
        Err(LaunchError::ByteSizeOverflow {
            len: (u32::MAX as usize) * (u32::MAX as usize),
            elem_size: 4,
        })
    );
    #[cfg(target_pointer_width = "32")]
    assert_eq!(
        overflow_err,
        Err(LaunchError::MatrixSizeOverflow {
            m: u32::MAX,
            n: 1,
            k: u32::MAX,
        })
    );
    assert_eq!(
        LaunchConfig::for_matmul_2d(16, 16, 0),
        Err(LaunchError::ZeroBlockDim)
    );
    assert_eq!(
        LaunchConfig::for_matmul_2d(16, 16, 33),
        Err(LaunchError::BlockTooLarge {
            threads: 33 * 33,
            max: MAX_THREADS_PER_BLOCK,
        })
    );

    // reduce_sum_v4_f32 alignment validation
    assert_eq!(validate_reduce_v4_256(r_noop, 0, 0, 0), Ok(()));
    assert_eq!(
        validate_reduce_v4_256(r_cap, u32::MAX as usize, 512, 8),
        Err(LaunchError::UnalignedPointer {
            buffer: "input",
            ptr: 8,
            align: 16,
        })
    );
    assert_eq!(
        validate_reduce_v4_256(r_cap, u32::MAX as usize, 512, 256),
        Ok(())
    );

    // matmul_regtiled_f32 launch configuration
    let rt_noop = LaunchConfig::for_matmul_regtiled(0, 130).expect("valid noop regtiled");
    assert!(rt_noop.is_noop());
    assert_eq!(rt_noop.grid, Dim3::new(0, 0, 1));
    assert_eq!(
        rt_noop.block,
        Dim3::new(MATMUL_REGTILED_BLOCK, MATMUL_REGTILED_BLOCK, 1)
    );
    let rt_odd = LaunchConfig::for_matmul_regtiled(130, 135).expect("valid odd regtiled");
    assert_eq!(
        rt_odd.grid,
        Dim3::new(
            135u32.div_ceil(MATMUL_REGTILED_BN),
            130u32.div_ceil(MATMUL_REGTILED_BM),
            1
        )
    );
    assert_eq!(rt_odd.grid, Dim3::new(2, 2, 1));
    assert_eq!(rt_odd.block, Dim3::new(16, 16, 1));

    // vec8 thread count and capped grid-stride vec4 validation
    assert_eq!(vec8_thread_count(0), 0);
    assert_eq!(vec8_thread_count(1), 1);
    assert_eq!(vec8_thread_count(4), 1);
    assert_eq!(vec8_thread_count(5), 2);
    assert_eq!(vec8_thread_count(7), 4);
    assert_eq!(vec8_thread_count(8), 1);
    assert_eq!(vec8_thread_count(9), 2);
    assert_eq!(vec8_thread_count(u32::MAX), 0x2000_0003);
    let v8_cfg =
        LaunchConfig::for_elementwise_vec8(257, DEFAULT_BLOCK_SIZE).expect("valid vec8 config");
    assert_eq!(v8_cfg.grid, Dim3::linear(1));
    assert_eq!(v8_cfg.count, 257);

    let gs_noop = LaunchConfig::for_elementwise_vec4_grid_stride(0, DEFAULT_BLOCK_SIZE, 384)
        .expect("valid gs noop");
    assert!(gs_noop.is_noop());
    assert_eq!(validate_launch_vec4_grid_stride(gs_noop, 0, 0, 0), Ok(()));
    let gs_cfg = LaunchConfig::for_elementwise_vec4_grid_stride(16 * 1024 * 1024, 256, 384)
        .expect("valid gs config");
    assert_eq!(gs_cfg.grid, Dim3::linear(384));
    assert_eq!(
        validate_launch_vec4_grid_stride(
            gs_cfg,
            16 * 1024 * 1024,
            16 * 1024 * 1024,
            16 * 1024 * 1024
        ),
        Ok(())
    );
    assert_eq!(
        LaunchConfig::for_elementwise_vec4_grid_stride(10, 256, 0),
        Err(LaunchError::ZeroGridDim)
    );

    // matmul_tf32_tc launch configuration and validate_matmul_elem (u16)
    let tc_noop = LaunchConfig::for_matmul_tf32_tc(0, 130).expect("valid noop tf32");
    assert!(tc_noop.is_noop());
    assert_eq!(tc_noop.grid, Dim3::new(0, 0, 1));
    assert_eq!(tc_noop.block, Dim3::linear(MATMUL_TF32_BLOCK));
    let tc_odd = LaunchConfig::for_matmul_tf32_tc(130, 135).expect("valid odd tf32");
    assert_eq!(
        tc_odd.grid,
        Dim3::new(
            135u32.div_ceil(MATMUL_TF32_BN),
            130u32.div_ceil(MATMUL_TF32_BM),
            1
        )
    );
    assert_eq!(tc_odd.grid, Dim3::new(3, 2, 1));
    assert_eq!(
        validate_matmul_elem(17, 19, 23, 17 * 23, 23 * 19, 17 * 19, 2, 2, 2),
        Ok(())
    );
}

#[test]
fn f32_f16_conversion_roundtrip() {
    assert_eq!(f32_to_f16_bits(0.0), 0x0000);
    assert_eq!(f32_to_f16_bits(-0.0), 0x8000);
    assert_eq!(f16_bits_to_f32(0x0000).to_bits(), 0.0_f32.to_bits());
    assert_eq!(f16_bits_to_f32(0x8000).to_bits(), (-0.0_f32).to_bits());
    assert_eq!(f32_to_f16_bits(1.0), 0x3c00);
    assert_eq!(f16_bits_to_f32(0x3c00), 1.0_f32);
    assert_eq!(f32_to_f16_bits(-2.5), 0xc100);
    assert_eq!(f16_bits_to_f32(0xc100), -2.5_f32);
    assert_eq!(f32_to_f16_bits(65_504.0), 0x7bff);
    assert_eq!(f16_bits_to_f32(0x7bff), 65_504.0_f32);
    assert_eq!(f32_to_f16_bits(65_520.0), 0x7c00);
    assert_eq!(f32_to_f16_bits(-65_520.0), 0xfc00);
    assert_eq!(f32_to_f16_bits(f32::INFINITY), 0x7c00);
    assert_eq!(f32_to_f16_bits(f32::NEG_INFINITY), 0xfc00);
    assert!(f16_bits_to_f32(0x7c00).is_infinite());
    assert!(f16_bits_to_f32(0xfc00).is_infinite());
    assert!(f16_bits_to_f32(0xfc00).is_sign_negative());
    let nan16 = f32_to_f16_bits(f32::NAN);
    assert!(f16_bits_to_f32(nan16).is_nan());
    // Subnormals: 2^-24 (0x0001) and largest subnormal (0x03ff) and smallest normal (0x0400).
    let tiny = 2.0_f32.powi(-24);
    assert_eq!(f32_to_f16_bits(tiny), 0x0001);
    assert_eq!(f16_bits_to_f32(0x0001), tiny);
    let max_sub = 1023.0_f32 * tiny;
    assert_eq!(f32_to_f16_bits(max_sub), 0x03ff);
    assert_eq!(f16_bits_to_f32(0x03ff), max_sub);
    let min_norm = 2.0_f32.powi(-14);
    assert_eq!(f32_to_f16_bits(min_norm), 0x0400);
    assert_eq!(f16_bits_to_f32(0x0400), min_norm);
}

fn conv_shape() -> Conv2dShape {
    Conv2dShape {
        n: 1,
        c: 1,
        h: 5,
        w: 5,
        k: 1,
        fh: 3,
        fw: 3,
        pad_h: 0,
        pad_w: 0,
        stride_h: 1,
        stride_w: 1,
        dilation_h: 1,
        dilation_w: 1,
    }
}

#[test]
fn cudnn_conv2d_output_dims() {
    let dims = conv_shape().validate().expect("valid base shape");
    assert_eq!((dims.out_h, dims.out_w), (3, 3));
    assert_eq!(
        (dims.input_elems, dims.filter_elems, dims.output_elems),
        (25, 9, 9)
    );

    let mut padded = conv_shape();
    padded.pad_h = 1;
    padded.pad_w = 1;
    let dims = padded.validate().expect("valid padded shape");
    assert_eq!((dims.out_h, dims.out_w), (5, 5));
    assert_eq!(dims.output_elems, 25);

    let mut strided = conv_shape();
    strided.stride_h = 2;
    strided.stride_w = 2;
    let dims = strided.validate().expect("valid strided shape");
    assert_eq!((dims.out_h, dims.out_w), (2, 2));
    assert_eq!(dims.output_elems, 4);

    let dilated = Conv2dShape {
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
    };
    let dims = dilated.validate().expect("valid dilated shape");
    assert_eq!((dims.out_h, dims.out_w), (8, 12));
    assert_eq!(
        (dims.input_elems, dims.filter_elems, dims.output_elems),
        (240, 54, 288)
    );

    let asymmetric = Conv2dShape {
        n: 2,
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
    };
    let dims = asymmetric.validate().expect("valid asymmetric shape");
    assert_eq!((dims.out_h, dims.out_w), (10, 7));
    assert_eq!(
        (dims.input_elems, dims.filter_elems, dims.output_elems),
        (378, 120, 560)
    );
}

#[test]
fn cudnn_conv2d_rejects_bad_shapes() {
    for field in ["n", "c", "h", "w", "k", "fh", "fw"] {
        let mut shape = conv_shape();
        match field {
            "n" => shape.n = 0,
            "c" => shape.c = 0,
            "h" => shape.h = 0,
            "w" => shape.w = 0,
            "k" => shape.k = 0,
            "fh" => shape.fh = 0,
            "fw" => shape.fw = 0,
            _ => unreachable!(),
        }
        assert_eq!(shape.validate(), Err(Conv2dError::ZeroDimension { field }));
    }

    for field in ["stride_h", "stride_w", "dilation_h", "dilation_w"] {
        let mut shape = conv_shape();
        match field {
            "stride_h" => shape.stride_h = 0,
            "stride_w" => shape.stride_w = 0,
            "dilation_h" => shape.dilation_h = 0,
            "dilation_w" => shape.dilation_w = 0,
            _ => unreachable!(),
        }
        assert_eq!(
            shape.validate(),
            Err(Conv2dError::ZeroStrideOrDilation { field })
        );
    }

    let mut too_small = conv_shape();
    too_small.h = 2;
    assert_eq!(
        too_small.validate(),
        Err(Conv2dError::KernelLargerThanInput {
            axis: "h",
            padded: 2,
            kernel: 3,
        })
    );
    too_small.pad_h = 1;
    assert!(too_small.validate().is_ok());

    let mut too_big = conv_shape();
    too_big.n = i32::MAX as u32 + 1;
    assert_eq!(
        too_big.validate(),
        Err(Conv2dError::DimensionOutOfRange {
            field: "n",
            value: u64::from(i32::MAX as u32 + 1),
        })
    );

    let mut pad_big = conv_shape();
    pad_big.pad_w = i32::MAX as u32 + 1;
    assert_eq!(
        pad_big.validate(),
        Err(Conv2dError::DimensionOutOfRange {
            field: "pad_w",
            value: u64::from(i32::MAX as u32 + 1),
        })
    );

    let overflow = Conv2dShape {
        n: i32::MAX as u32,
        c: i32::MAX as u32,
        h: i32::MAX as u32,
        w: i32::MAX as u32,
        k: 1,
        fh: 1,
        fw: 1,
        pad_h: 0,
        pad_w: 0,
        stride_h: 1,
        stride_w: 1,
        dilation_h: 1,
        dilation_w: 1,
    };
    assert_eq!(
        overflow.validate(),
        Err(Conv2dError::ElementCountOverflow { buffer: "input" })
    );
}

#[test]
fn cudnn_conv2d_rejects_output_dim_overflow() {
    let shape = Conv2dShape {
        n: 1,
        c: 1,
        h: 2,
        w: 1,
        k: 1,
        fh: 1,
        fw: 1,
        pad_h: i32::MAX as u32,
        pad_w: 0,
        stride_h: 1,
        stride_w: 1,
        dilation_h: 1,
        dilation_w: 1,
    };
    assert_eq!(
        shape.validate(),
        Err(Conv2dError::DimensionOutOfRange {
            field: "h",
            value: 4_294_967_296,
        })
    );
}

#[test]
fn cudnn_conv2d_validates_buffer_lengths() {
    let shape = conv_shape();
    let dims = shape.validate_lengths(25, 9, 9).expect("matching lengths");
    assert_eq!(dims.output_elems, 9);

    assert_eq!(
        shape.validate_lengths(24, 9, 9),
        Err(Conv2dError::BufferLengthMismatch {
            buffer: "input",
            expected: 25,
            actual: 24,
        })
    );
    assert_eq!(
        shape.validate_lengths(25, 8, 9),
        Err(Conv2dError::BufferLengthMismatch {
            buffer: "filter",
            expected: 9,
            actual: 8,
        })
    );
    assert_eq!(
        shape.validate_lengths(25, 9, 10),
        Err(Conv2dError::BufferLengthMismatch {
            buffer: "output",
            expected: 9,
            actual: 10,
        })
    );
}

#[test]
fn cudnn_status_names_and_error_display() {
    assert_eq!(cudnn_status_name(0), "CUDNN_STATUS_SUCCESS");
    assert_eq!(cudnn_status_name(2000), "CUDNN_STATUS_BAD_PARAM");
    assert_eq!(cudnn_status_name(5000), "CUDNN_STATUS_EXECUTION_FAILED");
    assert_eq!(cudnn_status_name(12_345), "CUDNN_STATUS_UNKNOWN");

    let err = CudaError::Conv2d(Conv2dError::ZeroDimension { field: "h" });
    assert_eq!(
        err.to_string(),
        "2-D convolution validation failed: h must be non-zero"
    );
    let err = CudaError::Conv2d(Conv2dError::BufferLengthMismatch {
        buffer: "input",
        expected: 25,
        actual: 24,
    });
    assert_eq!(
        err.to_string(),
        "2-D convolution validation failed: input buffer length 24 does not match expected 25"
    );
    let err = CudaError::DriverCall {
        op: "cudnnConvolutionForward",
        code: 2000,
        name: Some(cudnn_status_name(2000).to_owned()),
    };
    assert_eq!(
        err.to_string(),
        "cudnnConvolutionForward failed with CUDA error CUDNN_STATUS_BAD_PARAM (2000)"
    );
    let err = CudaError::NullHandle("cudnnCreate");
    assert_eq!(err.to_string(), "`cudnnCreate` returned a null handle");
    assert!(!matches!(&err, CudaError::DriverUnavailable(_)));
}

#[test]
#[ignore = "requires an NVIDIA GPU and CUDA driver"]
fn cuda_hardware_smoke_vector_add() {
    use crate::cuda_driver::{CudaContext, DeviceBuffer};

    let ctx = CudaContext::new(0).expect("CUDA GPU context");
    let module = ctx
        .load_ptx(&emit_vector_add(TARGET_SM_70))
        .expect("load sm_70 PTX");
    let func = module.function("vector_add").expect("vector_add symbol");

    let a_host = [1.5_f32, -0.0, 3.25, -7.5];
    let b_host = [-1.5_f32, -0.0, 0.75, 2.25];
    let a = DeviceBuffer::from_slice(&ctx, &a_host).expect("upload a");
    let b = DeviceBuffer::from_slice(&ctx, &b_host).expect("upload b");
    let mut out = DeviceBuffer::<f32>::alloc(&ctx, a_host.len()).expect("alloc out");
    func.launch_vector_add(&a, &b, &mut out, a_host.len() as u32, DEFAULT_BLOCK_SIZE)
        .expect("launch vector_add");
    let mut result = [0.0_f32; 4];
    out.copy_to_slice(&mut result).expect("download out");
    for i in 0..a_host.len() {
        assert_eq!(result[i].to_bits(), (a_host[i] + b_host[i]).to_bits());
    }
}
