use super::*;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaymentMethod {
    #[cfg(feature = "fixtures")]
    Simulated,
    Easypay,
    Alipay,
    WxpayNative,
    WxpayJsapi,
    Stripe,
    Airwallex,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderCreate {
    pub product_id: String,
    pub product_revision: String,
    pub method: PaymentMethod,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckoutAction {
    QrCode {
        value: String,
    },
    Redirect {
        url: String,
    },
    Component {
        reference: String,
    },
    WechatAuthorization,
    WechatBridge {
        app_id: String,
        timestamp: String,
        nonce: String,
        package: String,
        signature: String,
    },
    Pending,
}

impl From<runtime::checkout::StoredAction> for CheckoutAction {
    fn from(action: runtime::checkout::StoredAction) -> Self {
        use runtime::checkout::StoredAction as Stored;
        match action {
            Stored::QrCode { value } => Self::QrCode { value },
            Stored::Redirect { url } => Self::Redirect { url },
            Stored::Component { reference } => Self::Component { reference },
            Stored::WechatAuthorization => Self::WechatAuthorization,
            Stored::WechatBridge {
                app_id,
                timestamp,
                nonce,
                package,
                signature,
            } => Self::WechatBridge {
                app_id,
                timestamp,
                nonce,
                package,
                signature,
            },
            Stored::Pending => Self::Pending,
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    Pending,
    Cancelled,
    Expired,
    Paid,
    Late,
    Review,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FulfillmentStatus {
    Pending,
    Paused,
    Granted,
    Failed,
    Review,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OrderView {
    pub id: String,
    pub product_id: String,
    pub status: OrderStatus,
    pub total: Tender,
    pub fulfillment: FulfillmentStatus,
    pub next_action: Option<CheckoutAction>,
    pub created_at: String,
    pub expires_at: String,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct RefundRequest {
    pub amount: Tender,
    pub reason: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct RefundApproval {
    pub request_id: String,
    pub order_id: String,
    pub reason: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Adjustment {
    pub owner_id: String,
    pub original_id: Option<String>,
    pub change: Money,
    pub reason: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WalletView {
    pub booked: String,
    pub held: String,
    pub available: String,
    pub currency: String,
}

#[cfg(feature = "fixtures")]
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SimulatedNotice {
    pub order_id: String,
    pub instance_id: String,
    pub transaction_id: String,
    pub minor_units: String,
    pub currency: String,
    pub proof: String,
}
