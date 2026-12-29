pub enum Mode {
    Scan,
    Mobile,
}

pub struct Alipay {
    pub network: crate::Network,
    pub mode: Mode,
}
