// Generated from zeno-fcis/finite-i128/1. Pure code; no commit authority.
/// Evaluates the generated finite program; no commit authority.
#[rustfmt::skip]
pub fn transition(input: &[i128]) -> Option<[i128; 1]> {
    if input.len() != 7 { return None; }
    if !(0_i128..=1_i128).contains(&input[0]) { return None; }
    if !(0_i128..=1_i128).contains(&input[1]) { return None; }
    if !(0_i128..=1_i128).contains(&input[2]) { return None; }
    if !(0_i128..=1_i128).contains(&input[3]) { return None; }
    if !(0_i128..=1_i128).contains(&input[4]) { return None; }
    if !(0_i128..=1_i128).contains(&input[5]) { return None; }
    if !(0_i128..=1_i128).contains(&input[6]) { return None; }
    let v0: i128 = input[0];
    let _ = v0;
    let v1: i128 = input[1];
    let _ = v1;
    let v2: i128 = input[2];
    let _ = v2;
    let v3: i128 = input[3];
    let _ = v3;
    let v4: i128 = input[4];
    let _ = v4;
    let v5: i128 = input[5];
    let _ = v5;
    let v6: i128 = input[6];
    let _ = v6;
    let v7: i128 = 0_i128;
    let _ = v7;
    let v8: i128 = 1_i128;
    let _ = v8;
    let v9: i128 = 2_i128;
    let _ = v9;
    let v10: i128 = 3_i128;
    let _ = v10;
    let v11: i128 = 4_i128;
    let _ = v11;
    let v12: i128 = 5_i128;
    let _ = v12;
    let v13: i128 = 6_i128;
    let _ = v13;
    let v14: i128 = 7_i128;
    let _ = v14;
    let v15: i128 = 8_i128;
    let _ = v15;
    let v16: i128 = 9_i128;
    let _ = v16;
    let v17: i128 = 4_i128;
    let _ = v17;
    let v18: i128 = 3_i128;
    let _ = v18;
    let v19: i128 = 9_i128;
    let _ = v19;
    let v20: i128 = input[6];
    let _ = v20;
    let v21: i128 = if v20 == 1 { v17 } else { v14 };
    let _ = v21;
    let v22: i128 = if v5 == 1 { v21 } else { v15 };
    let _ = v22;
    let v23: i128 = if v4 == 1 { v22 } else { v13 };
    let _ = v23;
    let v24: i128 = if v3 == 1 { v23 } else { v12 };
    let _ = v24;
    let v25: i128 = if v20 == 1 { v18 } else { v14 };
    let _ = v25;
    let v26: i128 = if v5 == 1 { v25 } else { v9 };
    let _ = v26;
    let v27: i128 = if v4 == 1 { v26 } else { v8 };
    let _ = v27;
    let v28: i128 = if v3 == 1 { v27 } else { v12 };
    let _ = v28;
    let v29: i128 = if v5 == 1 { v19 } else { v9 };
    let _ = v29;
    let v30: i128 = if v4 == 1 { v7 } else { v8 };
    let _ = v30;
    let v31: i128 = if v1 == 1 { v24 } else { v29 };
    let _ = v31;
    let v32: i128 = if v2 == 1 { v28 } else { v30 };
    let _ = v32;
    let v33: i128 = if v0 == 1 { v31 } else { v32 };
    let _ = v33;
    if !(0_i128..=9_i128).contains(&v33) { return None; }
    Some([v33,])
}
