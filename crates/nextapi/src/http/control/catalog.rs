use super::CapabilityQuery;
use super::ListQuery;
use crate::http::dto::*;

#[utoipa::path(
    get, path = "/api/v2/capabilities", operation_id = "capabilities",
    params(CapabilityQuery),
    responses(
        (status = 200, body = CapabilityCatalog, headers(("ETag" = String, description = "Resource revision"))),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn capabilities(_query: CapabilityQuery) -> Result<CapabilityCatalog, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/admin/groups", operation_id = "listGroups",
    params(ListQuery),
    responses(
        (status = 200, body = Page<GroupView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_groups(_query: ListQuery) -> Result<Page<GroupView>, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/groups", operation_id = "createGroup",
    params(("Idempotency-Key" = String, Header)),
    request_body = GroupCreate,
    responses(
        (status = 201, body = GroupView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_group(
    _operation_id: String,
    _body: GroupCreate,
) -> Result<GroupView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    get, path = "/api/v2/admin/accounts", operation_id = "listAccounts",
    params(ListQuery),
    responses(
        (status = 200, body = Page<AccountView>),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn list_accounts(_query: ListQuery) -> Result<Page<AccountView>, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts", operation_id = "createAccount",
    params(("Idempotency-Key" = String, Header)),
    request_body = AccountCreate,
    responses(
        (status = 201, body = AccountView),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn create_account(
    _operation_id: String,
    _body: AccountCreate,
) -> Result<AccountView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    patch, path = "/api/v2/admin/accounts/{id}", operation_id = "updateAccount",
    params(("id" = String, Path), ("Idempotency-Key" = String, Header), ("If-Match" = String, Header)),
    request_body = AccountPatch,
    responses(
        (status = 200, body = AccountView),
        (status = 412, body = ErrorEnvelope),
        (status = 428, body = ErrorEnvelope),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn update_account(
    _id: String,
    _operation_id: String,
    _revision: String,
    _body: AccountPatch,
) -> Result<AccountView, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts/batch-preview", operation_id = "previewAccounts",
    request_body = BatchPreviewRequest,
    responses(
        (status = 200, body = BatchPreview),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn preview_accounts(_body: BatchPreviewRequest) -> Result<BatchPreview, ErrorEnvelope> {
    todo!()
}

#[utoipa::path(
    post, path = "/api/v2/admin/accounts/batches", operation_id = "changeAccounts",
    params(("Idempotency-Key" = String, Header)),
    request_body = BatchCommand,
    responses(
        (status = 200, body = Vec<BatchResult>),
        (status = 409, body = ErrorEnvelope),
        (status = "default", body = ErrorEnvelope),
    )
)]
pub async fn change_accounts(
    _operation_id: String,
    _body: BatchCommand,
) -> Result<Vec<BatchResult>, ErrorEnvelope> {
    todo!()
}
