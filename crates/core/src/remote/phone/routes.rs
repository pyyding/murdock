use super::wire::*;
use crate::remote::contract::table::routes;

routes! {
    GET "/v1/home" "fresh?" => Home;
    GET "/v1/branches" "repo" => BranchesView;
    GET "/v1/change" "repo pr? branch? commit?" => Change;
    GET "/v1/file" "repo pr? branch? commit? path rev" => FileView;
    GET "/v1/tree" "repo pr? branch? commit? dir? find?" => TreeView;
    GET "/v1/source" "repo pr? branch? commit? path" => FileView;
    GET "/v1/blame" "repo pr? branch? commit? path line? old?" => BlameView;
    GET "/v1/peek" "repo pr? branch? commit? name from line?" => PeekView;
    GET "/v1/build" "repo pr? branch? build" => BuildView;
    GET "/v1/build/log" "repo pr? branch? build step" => LogView;
    GET "/v1/plan" "repo branch pr? op head? how?" => PlanView;
    GET "/v1/shown" "repo pr? branch? commit? key" => ShownView;
    GET "/v1/artifact" "repo pr key remote?" => ArtifactView;
    GET "/v1/members" "repo" => Vec<MemberRow>;
    GET "/v1/moves" "repo key" => Moves;
    GET "/v1/find" "q repo? connection?" => Found;
    POST "/v1/act": ActRequest => ActAnswer;
    POST "/v1/edit": EditRequest => Done;
    POST "/v1/comment": CommentRequest => CommentRow;
    POST "/v1/review/add": CommentRequest => Done;
    POST "/v1/review/edit": KeptRequest => Done;
    POST "/v1/review/move": MoveRequest => Done;
    POST "/v1/review/send": SendRequest => Answered;
    POST "/v1/viewed": ViewedRequest => Done;
    POST "/v1/resolve": ResolveRequest => Done;
    POST "/v1/verdict": VerdictRequest => Answered;
    POST "/v1/build/rerun": RerunRequest => Done;
    POST "/v1/asset/add": AssetRequest => AssetAnswer;
    POST "/v1/asset/remove": AssetGone => Done;
    POST "/v1/report": ReportRequest => Done;
}
