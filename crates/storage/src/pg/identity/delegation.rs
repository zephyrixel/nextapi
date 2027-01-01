use crate::pg::{Error, Result, Tx};
use access::delegation::Binding;

/// Check the same delegation for a new write and for replay, holding it through commit.
pub(in crate::pg) async fn guard(tx: &mut Tx<'_>, actor: i64, binding: &Binding) -> Result<()> {
    let Binding {
        delegation,
        access,
        session,
        tool,
    } = binding;
    sqlx::query("SELECT 1 FROM mcp_grants g JOIN users u ON u.id=g.user_id JOIN mcp_sessions s ON s.delegation=g.id
        WHERE g.id=$1 AND u.id=$2 AND u.enabled AND g.revision=u.revision AND u.password_generation=g.generation
         AND g.revoked_at IS NULL AND g.access_hash=$3 AND g.access_until>clock_timestamp() AND g.expires_at>clock_timestamp()
         AND $4=ANY(g.scopes) AND (u.admin OR NOT $5) AND s.digest=$6 AND s.ready AND s.expires_at>clock_timestamp() FOR SHARE")
      .bind(delegation).bind(actor).bind(access).bind(tool).bind(access::delegation::admin_tool(tool)).bind(session)
      .fetch_optional(&mut **tx).await?.ok_or(Error::Forbidden)?;
    Ok(())
}
