//! OpenShow's own colours: warm ink surfaces, a teal accent for anything being
//! prepared and coral reserved for what the congregation is seeing.

pub struct Palette {
    pub base: u32,
    pub panel: u32,
    pub raised: u32,
    pub field: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub live: u32,
}

pub const PALETTE: Palette = Palette {
    base: 0x171519,
    panel: 0x201d23,
    raised: 0x2d2931,
    field: 0x131115,
    line: 0x38333d,
    text: 0xf1ecf0,
    muted: 0x9d94a3,
    accent: 0x3fb8a4,
    live: 0xf0705a,
};
