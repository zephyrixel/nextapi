pub struct ResponseUsage {
    pub input: u32,
    pub output: u32,
    pub total: u32,
    pub cached: Option<u32>,
}
