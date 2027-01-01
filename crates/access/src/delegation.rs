#[derive(Clone)]
pub struct Binding {
    pub delegation: i64,
    pub session: Vec<u8>,
    pub tool: &'static str,
    pub access: Vec<u8>,
}

pub fn admin_tool(tool: &str) -> bool {
    tool.starts_with("admin_")
}

pub fn allows(tool: &str, admin: bool, scopes: &[String]) -> bool {
    (admin || !admin_tool(tool)) && scopes.iter().any(|scope| scope == tool)
}
