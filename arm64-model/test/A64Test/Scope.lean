-- Copyright 2026 Liam Harris
-- SPDX-License-Identifier: Apache-2.0

import A64

namespace A64Test

/-! Words outside this cut's scope must decode to `none`, so a wrong or
uncovered encoding can never decode to a wrong instruction. The words
below were assembled with llvm-mc or clang. -/

open A64

theorem add32IsNone : decode 0x11000420 = none := by decide -- add w0, w1, #1
theorem adds32IsNone : decode 0x31000420 = none := by decide -- adds w0, w1, #1
theorem andLsrIsNone : decode 0x8A420C20 = none := by decide -- and x0, x1, x2, lsr #3
theorem bicIsNone : decode 0x8A220020 = none := by decide -- bic x0, x1, x2
theorem subsAsrIsNone : decode 0xEB820420 = none := by decide -- subs x0, x1, x2, asr #1
theorem cbz32IsNone : decode 0x34000000 = none := by decide -- cbz w0, .
theorem lsrShiftIsNone : decode 0x8B420C20 = none := by decide -- add x0, x1, x2, lsr #3
theorem movz32IsNone : decode 0x52800020 = none := by decide -- movz w0, #1
theorem adrpIsNone : decode 0x90000000 = none := by decide -- adrp x0, .
theorem addsHighIsNone : decode 0xB1400420 = none := by decide -- adds x0, x1, #1, lsl #12
theorem ornLsrIsNone : decode 0xAA620C20 = none := by decide -- orn x0, x1, x2, lsr #3
theorem mul32IsNone : decode 0x1B027C20 = none := by decide -- mul w0, w1, w2
theorem ubfx32IsNone : decode 0x53001C20 = none := by decide -- uxtb w0, w1
theorem ldrswIsNone : decode 0xB9800020 = none := by decide -- ldrsw x0, [x1]
theorem ldrPostIsNone : decode 0xF8408420 = none := by decide -- ldr x0, [x1], #8
theorem ldrOffsetIsNone : decode 0xF8626820 = none := by decide -- ldr x0, [x1, x2]
theorem ldrDoubleIsNone : decode 0xFD400020 = none := by decide -- ldr d0, [x1]
theorem ldaxrIsNone : decode 0xC85FFC20 = none := by decide -- ldaxr x0, [x1]
theorem ldaddIsNone : decode 0xF8220020 = none := by decide -- ldadd x2, x0, [x1]
theorem csnegIsNone : decode 0xDA820420 = none := by decide -- csneg x0, x1, x2, eq
theorem svcIsNone : decode 0xD4000001 = none := by decide -- svc #0
theorem faddHalfIsNone : decode 0x1EE32841 = none := by decide -- fadd h1, h2, h3
theorem faddLanesIsNone : decode 0x4E63D441 = none := by decide -- fadd v1.2d, v2.2d, v3.2d
theorem fnmaddIsNone : decode 0x1F631041 = none := by decide -- fnmadd d1, d2, d3, d4
theorem fmsubIsNone : decode 0x1F439041 = none := by decide -- fmsub d1, d2, d3, d4
theorem fcselIsNone : decode 0x1E630C41 = none := by decide -- fcsel d1, d2, d3, eq
theorem fcmpeIsNone : decode 0x1E622030 = none := by decide -- fcmpe d1, d2
theorem fcmpZeroIsNone : decode 0x1E602028 = none := by decide -- fcmp d1, #0.0
theorem fcvtHalfIsNone : decode 0x1E63C041 = none := by decide -- fcvt h1, d2
theorem frintxIsNone : decode 0x1E674041 = none := by decide -- frintx d1, d2
theorem fcvtasIsNone : decode 0x9E640041 = none := by decide -- fcvtas x1, d2
theorem fcvtzsFixedIsNone : decode 0x9E58F041 = none := by decide -- fcvtzs x1, d2, #4
theorem fmovImmediateIsNone : decode 0x1E6E1001 = none := by decide -- fmov d1, #1.0
theorem fmovRegisterIsNone : decode 0x1E604041 = none := by decide -- fmov d1, d2
theorem fmovHighIsNone : decode 0x9EAE0041 = none := by decide -- fmov x1, v2.d[1]
theorem cntAllIsNone : decode 0x4E205841 = none := by decide -- cnt v1.16b, v2.16b
theorem umovSecondIsNone : decode 0x0E033C41 = none := by decide -- umov w1, v2.b[1]

-- `sub sp, sp, #8`: register 31 in both fields; `exec` reads it as SP
-- here (tests in SP.lean).
theorem subSpDecodes : decode 0xD10023FF = some (.subImm 31 31 8) := by decide

end A64Test
