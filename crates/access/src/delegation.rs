pub struct Binding {
    pub delegation: i64,
    pub session: Vec<u8>,
    pub tool: &'static str,
    pub access: Vec<u8>,
}
