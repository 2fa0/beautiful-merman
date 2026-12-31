/// Returns the monospace terminal display width (`0`, `1`, or `2`) of a Unicode scalar.
pub(crate) fn char_display_width(ch: char) -> usize {
    let cp = ch as u32;
    if cp == 0
        || ch.is_control()
        || matches!(cp, 0x0300..=0x036F | 0x200B..=0x200D | 0xFE00..=0xFE0F)
    {
        return 0;
    }
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    ) {
        2
    } else {
        1
    }
}
