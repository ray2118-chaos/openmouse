use super::constants::{
    MACRO_DATA_MAX, MACRO_DATA_START, MACRO_DESC_BLOCKS, polling_divisor_for_rate,
};
use mouse_core::{
    CoreError, ExtendedButtonBinding, MacroAction, MacroKind, MacroStep, RepeatMode, Result,
};

pub fn encode_macro_bytecode(
    steps: &[MacroStep],
    repeat_mode: RepeatMode,
    repeat_count: u16,
    poll_hz: u16,
) -> Result<Vec<u8>> {
    if steps.is_empty() {
        return Err(CoreError::Protocol(
            "Macro must contain at least one step".to_string(),
        ));
    }
    let poll_div = polling_divisor_for_rate(poll_hz) as f32;
    let rep: u16 = match repeat_mode {
        RepeatMode::Hold | RepeatMode::Toggle => 1,
        RepeatMode::Once => repeat_count.max(1),
    };
    let mut out = vec![(rep & 0xFF) as u8, ((rep >> 8) & 0xFF) as u8];

    for st in steps {
        let ticks = ((st.delay_ms.max(1) as f32) / poll_div).round().clamp(1.0, 16000.0) as u32;
        let mut overflow_chunks = 0u32;
        let mut rem = ticks;
        while rem > 0x7F {
            overflow_chunks += 1;
            rem -= 0x7F;
        }
        let dbyte = (rem.max(1) as u8) & 0x7F;

        match st.kind {
            MacroKind::Key => {
                let b0 = if st.action == MacroAction::Down { dbyte | 0x80 } else { dbyte };
                out.push(b0);
                out.push(st.code);
            }
            MacroKind::Mouse => {
                let b0 = if st.action == MacroAction::Down { dbyte | 0x80 } else { dbyte };
                out.extend_from_slice(&[b0, 0xF8, st.code, 0x00]);
            }
            MacroKind::Xy => {
                let dx = st.dx as u16;
                let dy = st.dy as u16;
                out.extend_from_slice(&[
                    dbyte,
                    0xF6,
                    (dx & 0xFF) as u8,
                    (dx >> 8) as u8,
                    (dy & 0xFF) as u8,
                    (dy >> 8) as u8,
                ]);
            }
        }
        for _ in 0..overflow_chunks {
            out.extend_from_slice(&[0x7F, 0x00]);
        }
    }

    while !out.len().is_multiple_of(8) {
        out.push(0x00);
    }
    Ok(out)
}

pub fn encode_extended_tables(
    bindings: &[ExtendedButtonBinding],
    poll_hz: u16,
) -> Result<(Vec<u8>, Vec<u8>, [u8; 10])> {
    let mut desc = vec![0u8; MACRO_DESC_BLOCKS * 8];
    let mut blob = Vec::new();
    let poll_div = polling_divisor_for_rate(poll_hz);
    let mut next_addr = MACRO_DATA_START;

    for b in bindings {
        if b.profile >= 4 || b.slot >= 14 {
            continue;
        }
        let off = (b.profile * 14 + b.slot as usize) * 10;
        let func_code = b.button_code & 0x3F;
        if func_code == 0x2F && b.media_usage > 0 {
            desc[off] = poll_div.saturating_sub(1);
            desc[off + 3] = (b.media_usage & 0xFF) as u8;
            desc[off + 4] = ((b.media_usage >> 8) & 0xFF) as u8;
        } else if matches!(func_code, 0x2D | 0x3E | 0x3F) && !b.steps.is_empty() {
            let bc = encode_macro_bytecode(&b.steps, b.repeat_mode, b.repeat_count, poll_hz)?;
            if next_addr + bc.len() > MACRO_DATA_MAX {
                return Err(CoreError::Protocol(
                    "Onboard macro flash storage limit (0x0f20) exceeded".to_string(),
                ));
            }
            let addr = next_addr;
            blob.extend_from_slice(&bc);
            next_addr += bc.len();

            let step_count = b.steps.len();
            let toggle_flag = if b.repeat_mode == RepeatMode::Toggle { 1u8 } else { 0u8 };
            let hold_flag = if b.repeat_mode == RepeatMode::Hold { 1u8 } else { 0u8 };
            let fixed_flag = if b.repeat_mode == RepeatMode::Once { 1u8 } else { 0u8 };
            desc[off] = poll_div.saturating_sub(1);
            desc[off + 1] = ((step_count & 0x7F) as u8) | (toggle_flag << 7);
            desc[off + 5] = (addr & 0xFF) as u8;
            desc[off + 6] = (((hold_flag << 1) | fixed_flag) << 6) | (((addr >> 8) & 0x3F) as u8);
            desc[off + 7] = ((step_count >> 7) & 0x3F) as u8;
        }
    }

    let end_addr = MACRO_DATA_START + blob.len();
    let mut hdr_ptr = [0u8; 10];
    hdr_ptr[0] = (end_addr & 0xFF) as u8;
    hdr_ptr[1] = ((end_addr >> 8) & 0xFF) as u8;
    for i in 0..3 {
        let a = end_addr + (i + 1) * 8;
        hdr_ptr[2 + i * 2] = (a & 0xFF) as u8;
        hdr_ptr[3 + i * 2] = ((a >> 8) & 0xFF) as u8;
    }
    hdr_ptr[8] = 0x01;
    hdr_ptr[9] = 0x71;
    Ok((desc, blob, hdr_ptr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_macro_and_media_tables() {
        let b1 = ExtendedButtonBinding {
            profile: 0,
            slot: 8,
            button_code: 0x2F,
            label: "Play".into(),
            media_usage: 0x00CD,
            repeat_mode: RepeatMode::Once,
            repeat_count: 1,
            steps: vec![],
        };
        let b2 = ExtendedButtonBinding {
            profile: 1,
            slot: 7,
            button_code: 0x2D,
            label: "Copy".into(),
            media_usage: 0,
            repeat_mode: RepeatMode::Once,
            repeat_count: 1,
            steps: vec![
                MacroStep {
                    kind: MacroKind::Key,
                    code: 0xE0,
                    action: MacroAction::Down,
                    delay_ms: 10,
                    dx: 0,
                    dy: 0,
                },
                MacroStep {
                    kind: MacroKind::Key,
                    code: 0x06,
                    action: MacroAction::Up,
                    delay_ms: 10,
                    dx: 0,
                    dy: 0,
                },
            ],
        };
        let (desc, blob, hdr) = encode_extended_tables(&[b1, b2], 500).unwrap();
        assert_eq!(desc.len(), 560);
        assert_eq!(desc[8 * 10 + 3], 0xCD);
        assert_eq!(blob.len() % 8, 0);
        assert_eq!(hdr[8..10], [0x01, 0x71]);
    }
}
