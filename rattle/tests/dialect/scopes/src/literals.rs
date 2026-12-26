// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

macro_rules! labeled {
    ($name:ident) => { concat!(stringify!($name), " is {}") };
}

macro_rules! here {
    () => { line!() };
}

fn whereabouts() {
    assert!(line!() == 13);
    assert!(
        here!() == 15
    );
    assert!(file!().ends_with("src/literals.rs") && module_path!().ends_with("::literals"));
    assert!(include_str!("greeting.txt") == "say \"hello\"\n");
    assert!(include_str![r"greeting.txt"] == include_str!("greeting\x2etxt"));
    let bytes: &'static [u8; 12] = include_bytes!("greeting.txt");
    assert!(bytes[4] == b'"' && bytes[11] == b'\n' && bytes == b"say \"hello\"\n");
}

pub fn check() {
    whereabouts();
    assert!(concat!("a", 'b', 0x10, -1_0, 2.50, true) == "ab16-102.50true");
    assert!(concat!(0007f64, " ", -0_1_f32, " ", 007u8, " ", 0xff32) == "0007 -01 7 65330");
    assert!(stringify!(f ( a , b+1 )) == "f(a, b+1)");
    assert!(format!(labeled!(width), 3).as_str() == "width is 3");
}
