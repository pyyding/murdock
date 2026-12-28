use super::api::*;
use super::contract::table::routes;

routes! {
    GET "/v1/machine" => MachineInfo;
    POST "/v1/pair": PairRequest => PairResponse;
    GET "/v1/repos" => Repos;
    POST "/v1/push": PushRequest => PushResponse;
}

pub const LOOSE: &[&str] = &["/v1/usage", super::phone::PICTURE];
