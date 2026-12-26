-- SPDX-License-Identifier: Apache-2.0
import A64Test.Replay

/-! Replay the text captured by ../hardware/record.c. No native code is run
by this test. Each row starts from a fresh machine state. -/

namespace A64Test.Hardware

private def checkAll (text : String) : Check Unit := do
  let mut ids := []
  for line in text.splitOn "\n" do
    if line.isEmpty then continue
    let id := (line.splitOn "\t").headD ""
    if id.isEmpty || ids.contains id then throw s!"empty or duplicate case ID '{id}'"
    ids := id :: ids
    if let .error msg := replay line then throw s!"{id} {msg}"
  unless ids.length == 40 do throw s!"expected 40 hardware cases, got {ids.length}"

#eval show IO Unit from do
  if let .error msg := checkAll (include_str "../hardware/cases.tsv") then
    throw (IO.userError msg)

end A64Test.Hardware
