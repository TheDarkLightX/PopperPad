// Generated from zeno-fcis/finite-i128/1. Pure code; no commit authority.
/// Evaluates the generated finite program; no commit authority.
#[rustfmt::skip]
pub fn transition(input: &[i128]) -> Option<[i128; 1]> {
    if input.len() != 4 { return None; }
    if !(0_i128..=1_i128).contains(&input[0]) { return None; }
    if !(0_i128..=1_i128).contains(&input[1]) { return None; }
    if !(0_i128..=1_i128).contains(&input[2]) { return None; }
    if !(0_i128..=1_i128).contains(&input[3]) { return None; }
    let v0: i128 = input[0];
    let _ = v0;
    let v1: i128 = input[1];
    let _ = v1;
    let v2: i128 = input[2];
    let _ = v2;
    let v3: i128 = input[3];
    let _ = v3;
    let v4: i128 = 0_i128;
    let _ = v4;
    let v5: i128 = 1_i128;
    let _ = v5;
    let v6: i128 = 2_i128;
    let _ = v6;
    let v7: i128 = i128::from(v0 == 0);
    let _ = v7;
    let v8: i128 = i128::from(v2 == 1 && v7 == 1);
    let _ = v8;
    let v9: i128 = i128::from(v8 == 0);
    let _ = v9;
    let v10: i128 = i128::from(v1 == 1 && v9 == 1);
    let _ = v10;
    let v11: i128 = i128::from(v0 == 1 && v3 == 1);
    let _ = v11;
    let v12: i128 = i128::from(v11 == 0);
    let _ = v12;
    let v13: i128 = i128::from(v2 == 1 && v12 == 1);
    let _ = v13;
    let v14: i128 = if v13 == 1 { v6 } else { v4 };
    let _ = v14;
    let v15: i128 = if v10 == 1 { v5 } else { v14 };
    let _ = v15;
    if !(0_i128..=2_i128).contains(&v15) { return None; }
    Some([v15,])
}
