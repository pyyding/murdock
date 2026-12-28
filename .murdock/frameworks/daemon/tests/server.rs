impl Daemon {
    fn handle(&self, r: &Request) -> Response {
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/v1/machine") => self.machine(),
            ("POST", "/v1/pair") => self.pair(r),
            (_, path) => self.phone(r, path),
        }
    }

    fn most(path: &str, bearer: &str) -> usize {
        match path {
            "/v1/asset/add" if allowed(bearer) => MAX_PICTURE,
            _ => MAX_REQUEST,
        }
    }
}

fn read(path: &str, r: &Request) -> Result<Response> {
    if path == "/v1/home" {
        return home(r);
    }
    if path == PICTURE {
        return picture(r);
    }
    let said = match path {
        "/v1/change" => Response::json(200, &read::change(r)?),
        "/v1/artifact" => {
            let to = Allowed::default();
            Response::json(200, &artifact::read(r, to)?)
        }
        _ => Response::json(200, &read::build_log(r)?),
    };
    Ok(said)
}

fn write(path: &str, r: &Request) -> Response {
    if path == "/v1/viewed" {
        return run(r, viewed);
    }
    match path {
        "/v1/act" => run(r, |q| act::act(q)),
        _ => run(r, |q: wire::CommentRequest| act::comment(q)),
    }
}
