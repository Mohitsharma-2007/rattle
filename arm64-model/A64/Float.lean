-- Copyright 2026 Open Rattle contributors
-- SPDX-License-Identifier: Apache-2.0
module

public section

namespace A64

/-! Binary floating point as A64 computes it while FPCR is zero, which is how a process starts: results
are rounded to the nearest number, ties to the even one, subnormal numbers are kept, and a NaN operand
is the result. An operation takes and gives encodings as `Nat`. It computes the exact result, counted in
units of the smallest subnormal number, and rounds it once. The exceptions that FPSR collects are not
modelled. -/

/-- The widths of the exponent and fraction fields. -/
structure Format where
  exponent : Nat
  fraction : Nat

/-- Single precision, or with `double` double precision. -/
def format (double : Bool) : Format := if double then ⟨11, 52⟩ else ⟨8, 23⟩

namespace Format

/-- The bit of the sign; the bits below it are the magnitude. -/
def signBit (t : Format) : Nat := 1 <<< (t.exponent + t.fraction)
def infinity (t : Format) : Nat := ((1 <<< t.exponent) - 1) <<< t.fraction
/-- The bit of a NaN that a signaling one lacks. -/
def quietBit (t : Format) : Nat := 1 <<< (t.fraction - 1)
def defaultNan (t : Format) : Nat := t.infinity + t.quietBit
/-- The number one, in units. -/
def one (t : Format) : Nat := 1 <<< ((1 <<< (t.exponent - 1)) - 2 + t.fraction)

def negative (t : Format) (x : Nat) : Bool := t.signBit ≤ x
def magnitude (t : Format) (x : Nat) : Nat := x % t.signBit
def isNan (t : Format) (x : Nat) : Bool := t.infinity < t.magnitude x
def isQuiet (t : Format) (x : Nat) : Bool := t.isNan x && x &&& t.quietBit != 0
def isSignaling (t : Format) (x : Nat) : Bool := t.isNan x && x &&& t.quietBit == 0

end Format

/-- What an encoding that is not a NaN stands for. -/
inductive Number
  | finite (negative : Bool) (units : Nat)
  | infinite (negative : Bool)

def signed (negative : Bool) (n : Nat) : Int := if negative then -Int.ofNat n else Int.ofNat n

/-- How a quotient becomes a whole number: `away` goes to the nearest one as `nearest` does, with ties
away from zero. -/
inductive Rounding
  | nearest | away | up | down | zero

/-- `a / b` as a whole number; `negative` is the sign of the result. -/
def whole (mode : Rounding) (negative : Bool) (a b : Nat) : Nat :=
  let rest := a % b
  let more := match mode with
    | .nearest => b < 2 * rest || b == 2 * rest && a / b % 2 == 1
    | .away => b ≤ 2 * rest
    | .up => !negative && rest != 0
    | .down => negative && rest != 0
    | .zero => false
  a / b + more.toNat

namespace Format

def number (t : Format) (x : Nat) : Number :=
  let e := t.magnitude x >>> t.fraction
  let m := x % (1 <<< t.fraction)
  if e == 0 then .finite (t.negative x) m
  else if t.infinity ≤ t.magnitude x then .infinite (t.negative x)
  else .finite (t.negative x) (((1 <<< t.fraction) + m) <<< (e - 1))

def withSign (t : Format) (negative : Bool) (magnitude : Nat) : Nat :=
  (if negative then t.signBit else 0) + magnitude

/-- The encoding nearest to `a / b` units. The exponent is one more than the shift, and the highest bit of
the significand adds that one. -/
def round (t : Format) (negative : Bool) (a b : Nat) : Nat :=
  let shift := Nat.log2 (a / b) - t.fraction
  let code := (shift <<< t.fraction) + whole .nearest negative a (b <<< shift)
  t.withSign negative (min code t.infinity)

/-- As `round` of `total / b` units, where a zero is negative only if `zero` says so. -/
def roundSum (t : Format) (zero : Bool) (total : Int) (b : Nat) : Nat :=
  t.round (if total == 0 then zero else total < 0) total.natAbs b

/-- The first signaling NaN of the operands, or else their first NaN, made quiet; without a NaN `result`. -/
def orNan (t : Format) (operands : List Nat) (result : Nat) : Nat :=
  match operands.find? t.isSignaling <|> operands.find? t.isNan with
  | some nan => nan ||| t.quietBit
  | none => result

def negate (t : Format) (x : Nat) : Nat := x ^^^ t.signBit

/-- A sum, where neither operand is a NaN. -/
def sum (t : Format) (x y : Nat) : Nat :=
  match t.number x, t.number y with
  | .finite s u, .finite s' v => t.roundSum (s && s') (signed s u + signed s' v) 1
  | .infinite s, .infinite s' => if s == s' then x else t.defaultNan
  | .infinite _, .finite _ _ => x
  | .finite _ _, .infinite _ => y

def add (t : Format) (x y : Nat) : Nat := t.orNan [x, y] (t.sum x y)
def sub (t : Format) (x y : Nat) : Nat := t.orNan [x, y] (t.sum x (t.negate y))

/-- Zero times infinity. -/
def isInvalidProduct (t : Format) (x y : Nat) : Bool :=
  t.magnitude x == 0 && t.magnitude y == t.infinity || t.magnitude x == t.infinity && t.magnitude y == 0

def mul (t : Format) (x y : Nat) : Nat :=
  let negative := t.negative x != t.negative y
  t.orNan [x, y] <|
    if t.isInvalidProduct x y then t.defaultNan
    else match t.number x, t.number y with
      | .finite _ u, .finite _ v => t.round negative (u * v) t.one
      | _, _ => t.withSign negative t.infinity

def div (t : Format) (x y : Nat) : Nat :=
  let negative := t.negative x != t.negative y
  t.orNan [x, y] <|
    match t.number x, t.number y with
    | .finite _ 0, .finite _ 0 | .infinite _, .infinite _ => t.defaultNan
    | .infinite _, .finite _ _ | .finite _ _, .finite _ 0 => t.withSign negative t.infinity
    | .finite _ _, .infinite _ => t.withSign negative 0
    | .finite _ u, .finite _ v => t.round negative (u * t.one) v

/-- `a + x * y`, rounded once. A product that is invalid hides a quiet NaN in `a`. -/
def mulAdd (t : Format) (a x y : Nat) : Nat :=
  let negative := t.negative x != t.negative y
  if t.isInvalidProduct x y && !t.isSignaling a then t.defaultNan
  else t.orNan [a, x, y] <|
    match t.number x, t.number y, t.number a with
    | .finite _ u, .finite _ v, .finite s w =>
      t.roundSum (negative && s) (signed negative (u * v) + signed s (w * t.one)) t.one
    | .finite _ _, .finite _ _, .infinite _ => a
    | _, _, .finite _ _ => t.withSign negative t.infinity
    | _, _, .infinite s => if s == negative then a else t.defaultNan

/-- The largest number whose square is at most `n`, bit by bit from the top. -/
def root (n : Nat) : Nat :=
  (List.range (Nat.log2 n / 2 + 1)).foldr
    (fun i r => let next := r + 1 <<< i; if next * next ≤ n then next else r) 0

/-- A root that is not whole counts as half a unit more. It has more bits than a significand, so no
rounding can tell the two apart. -/
def sqrt (t : Format) (x : Nat) : Nat :=
  t.orNan [x] <|
    match t.number x with
    | .finite _ 0 | .infinite false => x
    | .finite true _ | .infinite true => t.defaultNan
    | .finite false u =>
      let r := root (u * t.one)
      t.round false (2 * r + (r * r != u * t.one).toNat) 2

/-- The value of an encoding that is not a NaN, on a scale that only keeps the order. -/
def rank (t : Format) (x : Nat) : Int := signed (t.negative x) (t.magnitude x)

/-- Operands of one rank are equal but for the sign of a zero, and then the negative zero is less. -/
def min (t : Format) (x y : Nat) : Nat :=
  t.orNan [x, y] (if t.rank x == t.rank y then x ||| y else if t.rank x < t.rank y then x else y)

def max (t : Format) (x y : Nat) : Nat :=
  t.orNan [x, y] (if t.rank x == t.rank y then x &&& y else if t.rank x < t.rank y then y else x)

/-- `pick`, but a number wins over a quiet NaN. -/
def preferNumber (t : Format) (pick : Nat → Nat → Nat) (x y : Nat) : Nat :=
  if t.isQuiet x && !t.isNan y then y
  else if t.isQuiet y && !t.isNan x then x
  else pick x y

/-- The number as a whole one. A zero keeps the sign. -/
def roundToWhole (t : Format) (mode : Rounding) (x : Nat) : Nat :=
  t.orNan [x] <|
    match t.number x with
    | .finite s u => t.round s (whole mode s u t.one * t.one) 1
    | .infinite _ => x

/-- As an integer of `bits` bits, toward zero. What does not fit becomes the nearest that does, and a NaN
zero. -/
def toInteger (t : Format) (isSigned : Bool) (bits x : Nat) : Int :=
  let least : Int := if isSigned then -Int.ofNat (1 <<< (bits - 1)) else 0
  let most : Int := Int.ofNat (1 <<< (if isSigned then bits - 1 else bits)) - 1
  if t.isNan x then 0
  else match t.number x with
    | .finite s u =>
      let n := signed s (whole .zero s u t.one)
      if n < least then least else if most < n then most else n
    | .infinite s => if s then least else most

def ofInteger (t : Format) (n : Int) : Nat := t.round (n < 0) (n.natAbs * t.one) 1

/-- The number in another format. A NaN keeps its sign and the highest bits of its fraction. -/
def convert (source target : Format) (x : Nat) : Nat :=
  if source.isNan x then
    let payload := (x % (1 <<< source.fraction)) <<< target.fraction >>> source.fraction
    target.withSign (source.negative x) (target.infinity ||| target.quietBit ||| payload)
  else match source.number x with
    | .finite s u => target.round s (u * target.one) source.one
    | .infinite s => target.withSign s target.infinity

end Format

end A64

end -- public section
