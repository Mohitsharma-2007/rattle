# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# The cases of variants.sh that break the library's own bodies.

# What each error is about: a function with open goals, or an answer in proofs/.
refused() {
    grep -oP '^error: `\K[^`]+(?=` has goals)' "$work/errors" || true
    grep -oP '^ *--> \K[^:]+\.antt:\d+' "$work/errors" | while IFS=: read file line; do
        head -n $line "$file" | grep -oP '^ {0,2}pub \K\S+' | tail -n 1
    done
}

# refuses CRATE NAME... These functions or answers fail, and no other. A large crate takes minutes, so one build has them all.
refuses() {
    if build_crate $1 2> "$work/errors"; then
        echo "$1 proves, and shouldn't"
        return 1
    fi

    diff <(refused | sort -u) <(printf '%s\n' "${@:2}" | sort)
    [[ $(grep -c '^error' "$work/errors") == $(refused | wc -l) ]] || { cat "$work/errors"; return 1; }
    printf "$1 fails:  %s\n" "${@:2}"
    restore
}

check_options() {
    local option=core/src/option.rt result=core/src/result.rt

    edit $option 'Some(*value)' '{ let copy = *value; Some(copy) }'
    edit $option 'mem::replace(self, Some(value))' 'Some(value)'
    edit $option 'if self.is_none()' 'if true'
    edit $option 'Some(_value) => other' 'Some(value) => { mem::forget(value); other }'
    edit $option 'None => other' 'None => None'
    edit $option 'if keep(&value)' 'if !keep(&value)'
    edit $result $'drop(f);\n                false' $'drop(f);\n                true'
    edit $result 'Err(_error) => other' 'Err(error) => { mem::forget(error); other }'
    edit core/src/ops.rt $'dropped it }\n    {\n        false' $'dropped it }\n    {\n        true'
    edit core/src/mem.rt '!T::drops_nothing()' 'false'
    refuses core ops-Drop-drops_nothing mem-needs_drop \
        option-impl-Option-T-{replace,4-get_or_insert_with,4-and,4-or,4-filter} \
        result-impl-Result-T-E-{is_ok_and,is_err_and,2-or}
}

check_unchecked() {
    local source=core/tests/unchecked/src/lib.rt

    edit $source 'index < items' 'index <= items'
    edit $source 'place < items' 'place <= items'
    edit $source 'text.is_char_boundary(len)' 'len <= text.len()'
    edit $source is_some is_none
    edit $source is_ok is_err
    edit $source '< 0xd800' '<= 0xd800'
    edit $source '% 2' '% 3'
    edit $source '% 10' '% 11'
    refuses core/tests/unchecked element clear start content success character is_odd digit
}

check_keyed_cell() {
    local source=core/tests/keyed_cell/src/lib.rt first='pub fn dropped'
    local loud='pub struct Loud; impl Drop for Loud { fn drop(&mut self) {} }'

    # Nothing limits what this value's drop does.
    edit $source "$first" "$loud impl HasKey for Loud { ghost Key = { ℕ }; ghost key = { λ _. 0 }; } $first"
    edit $source $'serial: 1 })\n}' $'serial: 1 });\n    let _loud = KeyedCell::new(Loud);\n    ticket\n}'
    refuses core/tests/keyed_cell dropped
}

check_slices() {
    local ends=core/src/slice/ends.rt index=core/src/slice/index.rt

    edit $ends 'Some(&self[0])' 'Some(&self[self.len() - 1])'
    edit $ends 'self.split_at(last).0' 'self.split_at(last).1'
    edit $ends 'self.len() < middle' 'self.len() <= middle'
    edit $ends 'index_mut(self, len - 1)' 'index_mut(self, 0)'
    edit $index $'Option<&\'a mut T> {\n        if self >= slice.len() {' $'Option<&\'a mut T> {\n        if self >= slice.len() { slice.reverse();'
    edit $index '  between(slice, if self.is_exhausted { end } else { self.start }, end)' '  between(slice, self.start, end)'
    edit core/src/slice/back_chunks.rt 'if len < size { 0 } else { len - size }' 'if len < size { len } else { len - size }'
    edit core/src/slice/back_chunks.rt 'if size == 0 { len } else { len % size }' 'if size == 0 { len } else { 0 }'
    edit core/src/slice/iter.rt 'round_down(len - 1, self.size)' 'round_down(len, self.size)'
    edit core/src/slice/parts.rt 'chunk_count(self.len, self.size)' 'self.len'
    edit core/src/slice/ascii.rt 'self.split_at(start).1' 'self.split_at(start).0'
    edit core/src/option/deref.rt 'Some(ToTarget::to_target(self.as_ref()?))' 'None'
    refuses core \
        slice-back_chunks-{before_last,left_over} slice-ascii-impl-RefSlice-a-u8-trim_ascii_start-returns \
        slice-iter-impl-DoubleEndedIterator-for-Chunks-a-T-next_back \
        slice-parts-impl-ExactSizeIterator-for-ChunksMut-a-T-len option-deref-impl-Option-T-as_deref \
        slice-ends-impl-RefSlice-a-T-{first,split_last-returns,split_at_checked} \
        slice-ends-impl-MutSlice-a-T-last_mut \
        slice-index-impl-SliceIndex-a-{mut-T-for-usize-get,T-for-RangeInclusive-usize-index}
}

check_moves() {
    local edit=core/src/slice/edit.rt iter=core/src/slice/iter.rt moves=core/src/slice/moves.rt parts=core/src/slice/parts.rt

    edit $edit 'if len > 0 {' 'if len > 1 {'
    edit $edit 'items[last] = value;' ''
    edit $moves 'rest.reverse();' ''
    edit $moves 'mem::swap(&mut self[index], &mut other[index]);' ''
    edit $parts 'Bound::Included(last) => after(*last, all.end)' 'Bound::Included(last) => *last'
    edit $parts 'if front == prefix' 'if front != prefix'
    edit $parts 'Some(patterns::split_last_mut(self))' 'Some(patterns::split_first_mut(self))'
    edit $parts 'split_at_most_mut(all, self.size)' 'split_at_most_mut(all, 1)'
    edit $iter 'self.rest = rest.split_at(1).1' 'self.rest = rest.split_at(size).1'
    edit core/src/slice/search.rt 'near) = (1, if' 'near) = (2, if'
    edit core/src/ops/bounds.rt 'if self.is_exhausted {' 'if false {'
    refuses core \
        slice-edit-{impl-MutSlice-a-T-copy_from_slice,fill_each} \
        slice-moves-impl-MutSlice-a-T-{rotate_left,swap_each_with} \
        slice-parts-{range,impl-RefSlice-a-T-strip_prefix,impl-MutSlice-a-T-split_last_mut} \
        slice-parts-impl-Iterator-for-ChunksMut-a-T-next slice-iter-impl-Iterator-for-Windows-a-T-next \
        slice-search-impl-RefSlice-a-T-is_sorted ops-bounds-impl-RangeBounds-T-for-RangeInclusive-T-{,2-}end_bound
}

check_iterators() {
    local iter=core/src/iter

    edit $iter/counting.rt 'self.count -= 1;' ''
    edit $iter/counting.rt 'replace(&mut self.count, 0)' 'self.count'
    edit $iter/counting.rt 'after_next % step' 'after_next / step'
    edit $iter/filtering.rt $'self.is_done = true;\n        None' 'None'
    edit $iter/filtering.rt '*is_done || !(' '!('
    edit $iter/joining.rt 'B::next(second)' 'None'
    edit $iter/joining.rt 'return next_or_clear(back)' 'return None'
    edit $iter/order.rt 'Some(None) => None' 'Some(None) => self.iter.next_back()'
    edit $iter/sources.rt 'self.next = (' '('
    edit $iter/iterator.rt 'wrapping_add(count, 1)' 'wrapping_add(count, 2)'
    edit $iter/iterator.rt 'if !predicate(item)' 'if predicate(item)'
    edit $iter/iterator.rt 'return Ordering::Greater' 'return Ordering::Less'
    edit $iter/iterator.rt 'Ordering::Less | Ordering::Equal = Ord' 'Ordering::Less = Ord'
    edit $iter/traits.rt 'so_far = function(so_far, item);' 'so_far = function(so_far, item); break;'
    refuses core \
        iter-counting-impl-{Iterator-for-{Take,Skip}-I-next,StepBy-I-remaining} \
        iter-filtering-impl-Iterator-for-{Take,Skip}While-I-P-next \
        iter-joining-impl-Iterator-for-{Chain-A-B,Flatten-I-U}-next \
        iter-order-impl-DoubleEndedIterator-for-Peeking-I-T-next_back \
        iter-sources-impl-Iterator-for-Successors-T-F-next \
        iter-iterator-Iterator-{count,all,cmp,max} iter-traits-DoubleEndedIterator-rfold
}

check_dangling() {
    local source=std/tests/dangling/src/main.rt first='fn one_element'
    local reads="Drop for Part<'a> { fn drop(&mut self) { println!(\"{self:?}\"); } } $first"

    edit $source "$first" "impl<'a> $reads"
    fails std/tests/dangling 'a drop that reads what has been dropped' 'dropped while it is borrowed'

    edit $source "$first" "unsafe impl<#[may_dangle] 'a> $reads"
    fails std/tests/dangling "the same, claiming that it doesn't" impl-Drop-for-Part-a-drop 'uses a lifetime which it marks'
}

check_exit_status() {
    local source=std/tests/exit_status/src/main.rt

    edit $source 'result ≡ 3 }' 'result ≡ 4 }'
    fails std/tests/exit_status 'claiming another status' main

    edit $source 'cond is_ok 0 1' '0'
    fails std/tests/exit_status 'claiming success for an error' reported
}

check_vectors() {
    local editing=alloc/src/vec/editing.rt

    edit $editing '.last_mut().unwrap()' '.first_mut().unwrap()'
    edit $editing 'self.remove_at(index)' 'self.remove_at(0)'
    edit $editing 'self.replace(index, last)' 'let carried = self.replace(index, last); self.replace(index, carried)'
    edit $editing 'move_tail(self, start, &mut rest)' 'move_tail(self, len, &mut rest)'
    edit $editing 'move_tail(other, 0, self)' 'move_tail(self, 0, other)'
    edit alloc/src/vec/removing.rt 'let is_kept = keep(gap.first());' 'let is_kept = !keep(gap.first());'
    edit $editing 'self.push(make());' 'make(); self.push(make());'
    edit alloc/src/vec.rt 'copy.extend_from_slice(elements);' ''
    edit alloc/src/vec.rt '  from_array(array)' '  let mut it = from_array(array); it.deref_mut().reverse(); it'
    edit alloc/src/vec/bounds.rt 'checked_index(self, index)' 'checked_index(self, usize::MAX)'
    edit alloc/src/vec/bounds.rt 'checked_index_mut(self, index)' 'checked_index_mut(self, usize::MAX)'
    edit alloc/src/vec/growing.rt 'checked_mul(N)' 'checked_sub(N)'
    edit alloc/src/vec/replacing.rt 'extract_first(&mut self.gap, &mut self.is_chosen)' 'Some(extract_first(&mut self.gap, &mut self.is_chosen).unwrap())'
    edit alloc/src/lang/rust.rt 'self.dedup_by(|later, earlier| T' 'self.first().unwrap(); self.dedup_by(|later, earlier| T'
    edit alloc/src/vec/removing.rt 'T::eq(gap.first(), gap.last_kept())' 'T::eq(gap.first(), gap.first())'
    edit alloc/src/vec/growing.rt 'extended_within(all, start, end)' 'extended_within(all, start - start, end)'
    edit alloc/src/vec/drain.rt 'self.gap.drop_middle();' ''
    edit alloc/src/vec/extending.rt 'elements.push(C::element_of(item))' 'elements.insert(0, C::element_of(item))'
    edit alloc/src/vec/removing.rt '{ self.pop() } else { None }' '{ None } else { self.pop() }'
    edit $editing 'additional <= capacity - len' 'additional <= capacity'
    edit alloc/src/vec/growing.rt 'self.set_capacity(needed)' 'self.set_capacity(len)'
    edit alloc/src/vec/copying.rt 'self.resize(len, value);' 'self.truncate(len);'
    edit alloc/src/vec/growing.rt 'self.as_mut_slice(), index)' 'self.as_mut_slice(), 0)'
    edit alloc/src/vec/raw_parts.rt '(*header).len = len' '(*header).len = 0'
    edit alloc/src/vec/raw_parts.rt 'capacity, len }' 'capacity: len, len }'
    refuses alloc vec-impl-From-{a-T,T-N}-for-Vec-T-from \
        vec-raw_parts-impl-Vec-T-{A-set_len,from_raw_parts}-by_hand \
        vec-editing-impl-Vec-T-A-try_reserve vec-growing-impl-Vec-T-A-{insert_mut,try_reserve_exact} \
        vec-copying-impl-Vec-T-resize_with_copies \
        vec-removing-{deduped,retained-loose-preserved} vec-growing-impl-Vec-T-A-extend_from_within-closure-1-FnOnce-call_once \
        vec-removing-impl-Vec-T-A-pop_if vec-drain-impl-Drop-for-Drain-a-T-drop \
        vec-extending-extended{,-loop-items-preserved} \
        vec-editing-impl-Vec-T-A-{push_mut-returns{,-clause-writes_back},remove,swap_remove-returns{,-clause-rest}} \
        vec-editing-impl-Vec-T-A-{split_off,append} \
        vec-bounds-impl-{Index-usize-for-Vec-T-index,IndexMut-usize-for-Vec-T-index_mut} vec-growing-impl-Vec-T-N-into_flattened \
        vec-replacing-impl-Iterator-for-ExtractIf-a-T-F-next lang-rust-impl-Vec-T-A-dedup \
        vec-editing-impl-Vec-T-A-resize_with-loop-missing-preserved
}

# Two threads could then share a cell. The answer is adapted, so that only the missing `T: Sync` fails.
check_sending() {
    edit std/src/sync/arc.rt '<T: Send + Sync> Send for Arc' '<T: Send> Send for Arc'
    edit std/proofs/Concurrency/Threads.antt '(λ is_send is_sync. arc_owns is_send is_sync' '(λ is_send. arc_owns is_send (hlevel by_shape)'
    if build_crate std 2> "$work/errors"; then
        echo "std proves, and shouldn't"
        return 1
    fi

    [[ $(refused) == *sync-arc-Arc-threads-by_hand* ]] && grep -q 'nothing proves.*IsSync' "$work/errors" ||
        { cat "$work/errors"; return 1; }
    echo 'std fails:  sending an Arc of a type that is only Send'
    restore
}

check_waits() {
    edit std/src/sync/once_lock.rt $'        }\n        self.wait()' $'        }\n        self.get().unwrap()'
    edit std/src/sync/once_lock.rt $'        result\n' $'        core::assert!(result.is_ok());\n        result\n'
    edit std/src/thread/scoped/handle.rt 'joiner: Some(child)' 'joiner: None'
    edit std/src/thread/orphans.rt 'let _ = cell.set(joiner);' 'cell.set(joiner).ok().unwrap();'
    refuses std sync-once_lock-impl-OnceLock-T-{set,2-initialize} \
        thread-scoped-handle-impl-ScopedJoinHandle-env-T-started thread-orphans-impl-Held-T-release
}

check_strs() {
    local ascii=core/src/char/ascii.rt search=core/src/str/search.rt

    edit $ascii "is_within(b'0', b'9', *self)" "is_within(b'0', b'8', *self)"
    edit core/src/char.rt 'if radix > 10 {' 'if radix > 11 {'
    edit core/src/str/index.rt 'Some(text.cut_at(self.start).1)' 'Some(text.cut_at(self.start).0)'
    edit core/src/str/edges.rt 'found -= 1;' 'found = 0;'
    edit core/src/str/pattern.rt 'len_if(first == *self, first)' 'len_if(first >= *self, first)'
    edit $search '(&mut pattern, 0)?.before.len()' '(&mut pattern, 1)?.before.len()'
    edit $search 'Some(self.cut_back(pattern.suffix_len(self)?).0)' 'Some(self.cut(pattern.suffix_len(self)?).1)'
    edit $search 'self.trim_start().trim_end()' 'self.trim_start()'
    refuses core char-ascii-impl-u8-is_ascii_digit char-impl-char-to_digit \
        str-index-impl-SliceIndex-a-str-for-RangeFrom-usize-get str-edges-impl-RefStr-a-floor_char_boundary \
        str-pattern-impl-Pattern-for-char-prefix_len str-search-impl-RefStr-a-{find,strip_suffix,trim}
}

check_strings() {
    local string=std/src/string.rt

    edit $string 'replace_between(position, position, text)' 'replace_between(position, position, "")'
    edit $string 'replace_between(position, end, "")' 'replace_between(end, end, "")'
    edit $string 'owned.push_str(text);' ''
    edit std/src/string/from_str.rt 'self.as_bytes(), count)' 'self.as_bytes(), count / 2)'
    edit std/src/string/from_str.rt 'as_bytes().to_ascii_lowercase()' 'as_bytes().to_ascii_uppercase()'
    edit std/src/string/drain.rt 'self.unread.end -= last.len_utf8();' 'last.len_utf8(); self.unread.end -= 1;'
    edit std/src/string/splicing.rt 'if keep(character) {' "if keep('a') {"
    edit std/src/shared.rt '$Pointer::new(BoxStr::from(text))' '$Pointer::new(BoxStr::from(""))'
    edit std/src/borrow/cow.rt 'Cow::Borrowed(text.as_str())' 'Cow::Borrowed("")'
    edit std/src/slice/copies.rt 'all.push(T::clone(element))' '{}'
    edit std/src/slice/copies.rt 'all, self, count)' 'all, self, 1)'
    edit std/src/ffi/os_string.rt 'S::as_ref(self)' 'RefOsStr::new("")'
    edit std/src/path/buffer.rt 'PathBuf::from(S::as_ref(text))' 'PathBuf::new()'
    edit std/src/path/buffer.rt 'removed, extension.as_ref().as_bytes()' 'removed, b""'
    edit std/src/ffi/os_string.rt 'other.as_ref().bytes' 'self.bytes'
    edit std/src/ffi/views.rt 'types.RootDir ↦ [ 47 ]' 'types.RootDir ↦ [ 46 ]'
    edit std/src/env/strings.rt 'name.as_ref().bytes' 'b""'
    refuses std slice-copies-impl-Repeat-for-a-T-repeat \
        ffi-os_string-impl-RefOsStr-a-2-eq_ignore_ascii_case ffi-views-impl-AsOsStr-for-Component-as_ref \
        env-strings-var_os ffi-os_string-impl-IntoOsStr-a-for-a-S-into_os_str path-buffer-impl-From-S-for-PathBuf-from \
        path-buffer-impl-PathBuf-set_extension-returns-clause-edits \
        string-impl-String-2-{insert_str,remove-returns} string-impl-From-str-for-String-from \
        string-from_str-{impl-StrExt-for-str-repeat-{from_valid-requires,returns},in_ascii_lowercase{,-from_valid-requires}} \
        string-drain-impl-DoubleEndedIterator-for-Drain-next_back-{invariant_of-self,returns} \
        string-splicing-sift-loop-read-preserved \
        shared-impl-From-str-for-{Arc,Rc}Str-from borrow-cow-impl-From-a-String-for-CowStr-a-from slice-copies-separate
}

check_integers() {
    local unsigned=core/src/num/unsigned signed=core/src/num/signed

    edit $unsigned/arithmetic.rt 'intrinsics::saturating_add(self, other)' 'intrinsics::saturating_sub(self, other)'
    edit $unsigned/arithmetic.rt 'if other > !self { !0 } else { self + other }' 'if other > !self { 0 } else { self + other }'
    edit $unsigned/arithmetic.rt 'let Some(value) = self.checked_sub(other)' 'let Some(value) = Some(self.saturating_sub(other))'
    edit $unsigned/arithmetic.rt 'if other > !self { None }' 'if other > !self || $width != $least && self > !0 / 2 { None }'
    edit $unsigned/dividing.rt 'if quotient * other == self { quotient } else { quotient + 1 }' 'quotient'
    edit $unsigned/dividing.rt '(self.rem_euclid(other), false)' '(if other == 0 { self } else { self.left_over(other) }, false)'
    edit $unsigned/carrying.rt 'sum < self || total < sum' 'sum < self'
    edit $unsigned/carrying.rt 'intrinsics::carrying_add(self, other, carry)' 'intrinsics::carrying_add(self, other, false)'
    edit $unsigned/mixed.rt '(wrapped, (wrapped < self) != (other < 0))' '(wrapped, wrapped < self)'
    edit $unsigned/powers.rt $'Some(exponent)\n' $'Some(0)\n'
    edit $unsigned/shifts.rt 'if amount < bits { self >> amount } else { 0 }' 'if amount < bits { self >> amount } else { self }'
    edit $signed/arithmetic.rt '(wrapped, (wrapped > self) != (other < 0))' '(wrapped, wrapped > self)'
    edit $signed/arithmetic.rt $'intrinsics::overflowing_sub(self, other)\n' $'(intrinsics::wrapping_sub(self, other), false)\n'
    edit $signed/dividing.rt 'let Some(value) = self.checked_rem(other)' 'let Some(value) = Some(self.wrapping_rem(other))'
    edit $signed/dividing.rt 'quotient - 1' 'quotient'
    edit $signed/powers.rt 'intrinsics::wrapping_sub(0, size)' 'size'
    edit $signed/shifts.rt 'let Some(value) = self.checked_shl(amount)' 'let Some(value) = Some(self.unbounded_shl(amount))'
    edit $signed/signs.rt 'else if self == 0 { 0 }' 'else if self == 1 { 0 }'
    edit core/src/num/nonzero/unsigned.rt 'self.get().ilog2()' 'self.get().trailing_zeros()'
    edit core/src/num/nonzero/signed.rt 'self.get().leading_zeros()' 'self.get().trailing_zeros()'
    edit core/src/num/float_parts.rt 'self.to_bits().to_be_bytes()' 'self.to_bits().to_le_bytes()'
    local names=(num-unsigned-arithmetic-impl-usize-checked_add num-float_parts-impl-f{32,64}-to_be_bytes) it
    for it in 8 16 32 64 128 size; do
        names+=(
            num-unsigned-arithmetic-impl-u$it-{saturating_add,strict_sub}
            num-unsigned-dividing-impl-u$it-{div_ceil,overflowing_rem}
            num-unsigned-{carrying-impl-u$it-carrying_add,mixed-impl-u$it-overflowing_add_signed}
            num-unsigned-{powers-impl-u$it-checked_ilog,shifts-impl-u$it-unbounded_shr-returns}
            num-signed-dividing-impl-i$it-{checked_div_euclid,strict_rem}
            num-signed-{arithmetic-impl-i$it-overflowing_sub,powers-impl-i$it-wrapping_pow-returns}
            num-signed-{shifts-impl-i$it-strict_shl,signs-impl-i$it-signum}
            num-nonzero-{unsigned-impl-NonZero-u$it-ilog2,signed-impl-NonZero-i$it-leading_zeros}
        )
    done
    refuses core "${names[@]}"
}

check_elementary() {
    local folder=core/src/num/elementary

    edit $folder/exp.rt '0.001388888888888889, middle' '0.001388888888888891, middle'
    edit $folder/exp.rt $'self < 0.0 {\n            -1.0' $'self < 0.0 {\n            1.0'
    edit $folder/log.rt 'ln_with_root(x, -1.0)' 'ln_with_root(x, 1.0)'
    edit $folder/log.rt '(self.ln()) / rounding_cast(base.ln())' '(base.ln()) / rounding_cast(self.ln())'
    edit $folder/arc.rt 'new(self.abs()), MaybeNan::new(other.abs())' 'new(other.abs()), MaybeNan::new(self.abs())'
    edit $folder/quarter_turns.rt '0x5603_3046_fc7b_6bab' '0x5603_3046_fc7b_6baa'
    edit $folder/trig.rt 'signed_sine(split(size), self)' 'signed_sine(split(size), size)'
    edit $folder/narrow.rt '(nearest(sine), nearest(cosine))' '(nearest(cosine), nearest(cosine))'
    edit $folder/tables/narrow_log.rt '1.3303871434361647e154' '1.330387143436165e154'
    edit $folder/nearest/refined/search.rt 'bits % 2 == 1' 'bits % 2 == 0'
    edit $folder/lanes/exp.rt 'r + offset' 'rough + offset'
    edit $folder/faithful/trig.rt 'excess + gained' 'excess - gained'
    edit $folder/lanes/pairs.rt '6.55e-11' '6.55e-12'
    refuses core \
        num-elementary-{exp-evaluate,log-wide_acosh,quarter_turns-word,tables-narrow_log-mark,lanes-exp-exp}-returns \
        num-elementary-lanes-pairs-small_exp-returns \
        num-elementary-faithful-trig-cos-returns \
        num-elementary-{arc-impl-f64-atan2,exp-impl-f64-exp_m1,trig-impl-f64-sin}-returns-clause-same \
        num-elementary-nearest-refined-search-impl-Function-rounds_above-returns \
        num-elementary-log-impl-f64-log{,-returns-clause-near} \
        num-elementary-narrow-impl-f32-sin_cos{,-returns-then-is_clear-clause-sine}
}

check_raw_pointers() {
    local casts=core/src/ptr/casts.rt

    edit $casts 'self.addr() == 0' 'self.addr() == 1'
    edit $casts 'self as *' '0 as *'
    edit core/src/ptr.rt 'self as *' '0 as *'
    edit core/src/ptr.rt 'one.addr() == other.addr()' 'one.addr() <= other.addr()'
    refuses core ptr-{eq,addr_eq} ptr-casts-impl-const-T-is_null ptr-impl-{const,mut}-T-cast-by_hand \
        ptr-casts-impl-{const-T-cast_mut,mut-T-cast_const}-by_hand
}

check_defaults() {
    edit core/src/default.rt 'default_is!(false, false; bool)' 'default_is!(true, false; bool)'
    edit core/src/default.rt 'default_is!(0.0, specs::Numbers::F64::zero; f64, MaybeNan<f64>)' 'default_is!(-0.0, specs::Numbers::F64::zero; f64, MaybeNan<f64>)'
    edit core/src/mem.rt '  replace(place, T::default())' '  let old = replace(place, T::default()); replace(place, old)'
    refuses core default-impl-Default-for-{bool,f64,MaybeNan-f64}-default mem-take
}

check_collections() {
    local folder=std/src/collections boxed=alloc/src/boxed/slice.rt

    edit $folder/binary_heap.rt 'as_slice().first()' 'as_slice().last()'
    edit $folder/hash_map/disjoint.rt 'other == slot' 'other >= slot'
    edit std/src/slice/copies.rt 'checked_mul(count)' 'checked_sub(count)'
    edit std/src/lang/rust/collections/binary_heap.rt 'self.0.pop()?' 'self.0.pop().unwrap()'
    edit std/src/lang/rust/queues.rt 'T::partial_cmp(one, another)?' 'T::partial_cmp(one, another).unwrap()'

    # Each gives or keeps a key other than the stored one.
    edit $folder/btree_map/methods.rt 'self.get_by(Query(key))' 'Some((self.first_key_value()?.0, self.get_by(Query(key))?.1))'
    edit $folder/btree_set/methods.rt 'Some(self.map.get_key_value(key)?.0)' 'self.map.get_key_value(key)?; self.first()'
    edit $folder/btree_set/methods.rt 'Some(self.map.remove_entry(key)?.0)' 'self.map.remove_entry(key)?; self.pop_first()'
    edit $folder/btree_set/methods.rt 'ByOrd)' 'ByOrd).and(None)'
    edit $folder/hash_map/map.rt 'self.0.raw.get_key_value(key, &self.0.hasher)' 'Some((self.keys().next()?, self.get(key)?))'
    edit $folder/hash_map/entry.rt '&self.map.raw.used(self.slot).0' 'super::Keys(self.map.raw.iter()).next().unwrap_or(&self.map.raw.used(self.slot).0)'
    edit $folder/hash_set.rt 'Some(self.map.get_key_value(key)?.0)' 'self.map.get_key_value(key)?; self.iter().next()'
    edit $folder/hash_set.rt 'self.map.insert(key, ()).is_none()' 'let was = self.remove(&key); self.map.insert(key, ()); !was'
    edit $folder/hash_set/methods.rt 'Some(self.map.remove_entry(key)?.0)' 'self.contains(key); None'
    edit $folder/hash_set/methods.rt 'self.map.0.replace_key(key)' 'self.insert(key); None'
    edit $folder/hash_map/sifting.rt 'if !keep(key, value) {' 'if keep(key, value) {'
    edit $folder/hash_map/map.rt ' self.insert(key, value);' ' self.remove(&key); self.insert(key, value);'
    edit $folder/hash_set.rt ' self.insert(key);' ' self.remove(&key); self.insert(key);'
    edit $folder/hash_set.rt ' self.insert(*item);' ' self.remove(item); self.insert(*item);'
    edit $folder/vec_deque/search.rt 'Ordering::Greater => high = middle' 'Ordering::Greater => high = low'
    edit $folder/vec_deque/search.rt '{ Ordering::Less } else { Ordering::Greater }' '{ Ordering::Greater } else { Ordering::Less }'
    edit $folder/vec_deque.rt 'if test(self.front_mut()?)' 'if test(self.front_mut().unwrap())'
    refuses std collections-binary_heap-impl-BinaryHeap-T-A-{peek,peek-returns-clause-greatest} \
        collections-vec_deque-search-impl-VecDeque-T-{binary_search_by-loop-low-preserved,partition_point-closure-1-FnMut-call_mut} \
        collections-vec_deque-impl-VecDeque-T-pop_front_if \
        collections-hash_map-disjoint-is_among \
        slice-copies-impl-Repeat-for-a-T-repeat lang-rust-collections-binary_heap-impl-BinaryHeap-T-3-pop \
        lang-rust-queues-impl-LoosePartialOrd-for-{VecDeque,LinkedList}-T-partial_cmp \
        collections-btree_map-methods-impl-RawMap-K-V-2-get_key_value{,-returns,-returns-clause-key} \
        collections-btree_set-methods-impl-BTreeSet-K-{get,2-take,2-replace-returns-clause-replaces} \
        collections-hash_map-map-impl-HashMap-K-V-S-2-get_key_value \
        collections-hash_map-sifting-impl-RawMap-K-V-retain-loop-cursor-preserved \
        collections-hash_map-entry-impl-OccupiedEntry-a-K-V-S-key-returns \
        collections-hash_map-map-impl-Extend-K-V-for-HashMap-K-V-S-extend-loop-key-preserved \
        collections-hash_set-impl-Extend-{K-for-HashSet-K-S-extend-loop-key,a-K-for-HashSet-K-S-extend-loop-item}-preserved \
        collections-hash_set-impl-HashSet-K-S-{get,2-insert} collections-hash_set-methods-impl-HashSet-K-S-{take,2-replace}

    edit $boxed '  boxed.into_vec()' '  let mut it = boxed.into_vec(); it.as_mut_slice().reverse(); it'
    edit $boxed '  Vec::<T>::from(array).into' '  let mut it = Vec::<T>::from(array); it.as_mut_slice().reverse(); it.into'
    edit $boxed '  in_same_block(boxed).into' '  let mut it = in_same_block(boxed); it.as_mut_slice().reverse(); it.into'
    refuses alloc boxed-slice-impl-From-{BoxSlice-T-for-Vec-T,T-N-for-BoxSlice-T}-from \
        boxed-slice-impl-FromArray-Box-T-N-for-BoxSlice-T-from_array
}

check_refusals() {
    local folder=std/src/collections

    edit $folder/btree_map/fallible.rt 'self.children.pop();' ''
    edit $folder/btree_map/fallible.rt 'return Err((key, value, Some(gap)));' 'return Ok(None);'
    edit $folder/btree_map/room.rt $'!has_room {\n        return false;' $'!has_room {\n        out_of_memory();'
    edit $folder/btree_map/row.rt 'block.free(0, capacity as usize);' 'block.free(0, capacity as usize); self.len = kept as u16;'
    edit $folder/btree_set.rt 'return Ok(old.is_none())' 'return Ok(old.is_some())'
    refuses std collections-btree_map-fallible-impl-Node-K-V-2-try_split_child-returns-else-try_split-clause-stays \
        collections-btree_map-fallible-impl-RawMap-K-V-put_in_leaf collections-btree_map-room-relocate \
        collections-btree_map-row-impl-Row-K-V-2-try_split collections-btree_set-impl-BTreeSet-K-3-try_put
}

check_operators() {
    local ops=core/src/ops time=core/src/time.rt

    edit $ops/range.rt 'self.start <= *item && *item < self.end' 'self.start <= *item && *item <= self.end'
    edit $ops/range.rt '!self.is_exhausted && ' ''
    edit $ops/bounds.rt 'Excluded(start) => *start < *item' 'Excluded(start) => *start <= *item'
    edit core/src/cmp.rt 'Self::cmp(&least, &greatest).is_gt()' '!Self::cmp(&least, &greatest).is_lt()'
    edit core/src/cmp.rt '!self.is_gt()' 'self.is_lt()'
    edit core/src/cmp/extremes.rt 'is_gt() { second } else { first }' 'is_ge() { second } else { first }'
    edit core/src/cmp/extremes.rt 'is_lt() { first } else { second }' 'is_le() { first } else { second }'
    edit core/src/array.rt 'let mut items = self.iter();' 'let mut items = self.iter(); items.next();'
    edit core/src/future/sources.rt 'Ready(Some(value))' 'let _ = crate::slot::from_array([value]); Ready(None)'
    edit core/src/num.rt 'self != self' 'self == self'
    edit core/src/num/partial.rt 'self > greatest' 'self >= greatest'
    edit core/src/convert/fallible.rt ' & $keeps_sign' ''
    edit core/src/char/convert.rt 'u8::try_from(character as u32)' 'u8::try_from(character as u32 % 256)'
    edit $ops/add.rt '(i8, bool) = overflowing_add(self, other)' '(i8, bool) = overflowing_add(self, self)'
    edit $ops/neg.rt 'self == -0x80 {' 'self <= -0x7f {'
    edit $ops/forwarded.rt '*self = Shl::shl(*self, other);' 'Shl::shl(*self, other);'
    edit $ops/shl.rt 'if other >= 8 {' $'if self == 64 && other == 1 {\n            return 0;\n        }\n        if other >= 8 {'
    edit $time 'else if secs > 0' 'else if secs > 1'
    edit $time 'nanos: (rest / divisor) as u32' 'nanos: (rest / divisor / 2) as u32'
    edit core/src/time/operators.rt '*self = self.sub(other);' '*self = self.saturating_add(other);'
    refuses core \
        ops-range-impl-{Range-T,RangeInclusive-T-2}-contains ops-bounds-RangeBounds-contains \
        cmp-impl-Ordering-is_le cmp-extremes-{min_by,max_by_key} array-impl-T-N-each_ref future-sources-ready \
        cmp-Ord-clamp num-impl-f64-is_nan num-partial-impl-f{32,64}-clamp-returns \
        num-impl-MaybeNan-f{32,64}-2-is_nan num-partial-impl-MaybeNan-f{32,64}-clamp \
        convert-fallible-impl-TryFrom-i8-for-u{8,16,32,64,128,size}-try_from \
        convert-fallible-impl-TryFrom-i16-for-u{16,32,64,128,size}-try_from \
        convert-fallible-impl-TryFrom-i{32,size}-for-u{32,64,128,size}-try_from \
        convert-fallible-impl-TryFrom-i64-for-u{64,128,size}-try_from \
        convert-fallible-impl-TryFrom-{i128-for-u128,u8-for-i8,u16-for-i8,u16-for-i16,u128-for-i128}-try_from \
        convert-fallible-impl-TryFrom-u32-for-i{8,16,32,size}-try_from \
        convert-fallible-impl-TryFrom-u{64,128,size}-for-i{8,16,32,64,size}-try_from \
        char-convert-impl-TryFrom-char-for-u8-try_from \
        ops-add-impl-Add-for-i8-add ops-neg-impl-Neg-for-i8-neg ops-forwarded-impl-ShlAssign-for-u64-shl_assign \
        ops-shl-impl-Shl-u64-for-{u,i}8-shl \
        time-impl-Duration-checked_{sub,div-{returns,invariant_of-result}} time-operators-impl-SubAssign-for-Duration-sub_assign
}

check_system() {
    local time=std/src/time

    edit $time/clock.rt 'from_le_bytes([i, j, k, l])' 'from_le_bytes([j, i, k, l])'
    edit $time/clock.rt 'if answer != 0' 'if answer > 0'
    edit $time/instant.rt 'Instant::now().duration_since(*self)' 'self.duration_since(Instant::now())'
    edit $time/system.rt 'Reading::try_realtime()?.since(self.0)' 'self.0.since(Reading::try_realtime()?)'
    refuses std time-clock-impl-Reading-{decode,now-io-returns} time-instant-impl-Instant-elapsed-io-returns \
        time-system-impl-SystemTime-try_elapsed-io-returns
}

check_streams() {
    local io=std/src/io

    edit $io/read.rt '*self = bytes.split_at(count).1;' ''
    edit $io/read.rt 'rest = rest.split_at_mut(count).1' '{}'
    edit $io/read.rt $'unwrap()),\n            Err(error) => error.unless_interrupted()?,' $'unwrap()),\n            Err(_) => {}'
    edit $io/output.rt '*rest = bytes.split_at(count).1' '*rest = bytes.split_at(bytes.len()).1'
    edit $io/output.rt 'if written < bytes.len()' 'if written > bytes.len()'
    edit $io/buf_read.rt 'bytes.split_at(index + 1).0' 'bytes.split_at(index).0'
    edit $io/buf_reader.rt 'SeekFrom::Current(offset - ahead)' 'position'
    edit $io/buf_writer.rt 'keep_last(pending, left);' 'keep_last(pending, left - left);'
    edit $io/cursor.rt 'self.pos = base - distance;' 'self.pos = distance;'
    edit $io/adapters.rt 'self.is_first_done = true;' ''
    edit $io/util.rt 'total = wide_sum(total, count);' 'total = wide_sum(total, 1);'
    edit $io/output.rt 'self.error = Some(error);' 'let _lost = error;'
    edit $io/to_end.rt 'bytes.len() - start' 'bytes.len() - start / 2'
    edit $io/to_end.rt 'Err(errno) => return Err(errno)' 'Err(_) => return Ok(bytes.len() - start)'
    edit std/src/fmt/formatter.rt 'self.is_at_line_start = character' $'if depth == 0 {\n            return Err(super::Error);\n        }\n        self.is_at_line_start = character'
    edit std/src/fmt/formatter.rt 'unwrap_or(Radix::Decimal)' 'unwrap_or(Radix::Octal)'
    edit std/src/fmt/formatter.rt 'self.write_any(prefix)?;' 'self.write_any(sign)?;'
    edit std/src/fmt/quoted.rt $' & (byte != b\'"\')' ''
    edit std/src/fmt/builders.rt '(false, false) => ", "' '(false, false) => ","'
    edit std/src/fmt/derived.rt 'f.push_str(", ")' 'f.push_str(",")'
    edit std/src/fmt.rt 'f.write_str("\\t")' 'f.write_str("\\n")'
    edit std/src/net/socket.rt 'Instant::try_now()?;' 'Instant::now();'
    refuses std \
        io-read-{impl-Read-for-u8-read,fill_by_reading-loop-rest-preserved,append_rest-loop-reader-preserved} \
        io-output-{write_from-loop-rest-preserved,if_whole} \
        io-buf_read-through-{overflow_add-result,returns-clause-is} \
        io-buf_reader-impl-Seek-for-BufReader-R-seek \
        io-buf_writer-impl-BufWriter-W-write_pending-returns \
        io-cursor-impl-Cursor-T-2-go_from io-adapters-impl-Read-for-Chain-A-B-read \
        io-util-copy-loop-reader-{preserved,2-init,2-preserved} \
        io-output-impl-fmt-Write-for-AsText-W-write_str io-read-fill_by_reading \
        io-to_end-read_to_end{,-io-returns-in_0,-io-returns-in_default} \
        fmt-formatter-impl-Formatter-{a-W-debug_radix,W-pad_number-returns} fmt-{quoted-is_plain,escape-returns} \
        fmt-builders-impl-Entries-a-b-start-returns-clause-adds fmt-derived-separate-returns \
        fmt-formatter-impl-Formatter-W-put net-socket-impl-Socket-connect_timeout
}
