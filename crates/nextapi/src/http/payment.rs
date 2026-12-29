pub enum Callback {
    EasypayGet,
    EasypayPost,
    Alipay,
    Wxpay,
    Stripe,
    Airwallex,
}

pub struct Notification {
    pub entry: Callback,
    pub instance: commerce::InstanceId,
    pub notice: commerce::BoundedNotice,
}

pub async fn receive(
    _notification: Notification,
    _instances: &crate::adapters::RailInstances,
    _rail: &payments::Rail,
) -> commerce::RailReply {
    todo!()
}
