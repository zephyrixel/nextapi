pub enum Mode {
    Native,
    JsApi,
}

pub struct Wxpay {
    pub network: crate::Network,
    pub mode: Mode,
    pub application: String,
}
