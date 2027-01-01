use core_types::Currency;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tender {
    pub currency: Currency,
    pub minor_units: i128,
    pub scale: u8,
}
