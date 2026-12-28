//! The table of real searches a person can add to: `testdata/search/queries.txt`.

use murdock_core::fuzzy::{Field, Query, rank};

#[test]
fn every_search_in_the_table_finds_its_file_first() {
    let shop = paths(include_str!("../../../testdata/search/shop.txt"));
    let own = paths(include_str!("../../../testdata/search/murdock.txt"));
    let mut wrong = Vec::new();
    for line in include_str!("../../../testdata/search/queries.txt").lines() {
        let Some((typed, want)) = line.split_once(" > ").filter(|_| !line.starts_with('#')) else { continue };
        let (files, typed) = match typed.strip_prefix("shop: ") {
            Some(typed) => (&shop, typed),
            None => (&own, typed),
        };
        assert!(files.contains(&want), "{want} is not one of the files");
        let query = Query::new(typed);
        let found = rank(&query, files, 3, |r, p| r.fit(&[Field::Path(p)]));
        if found.first().map(|(ix, _)| files[*ix]) != Some(want) {
            let got: Vec<&str> = found.iter().map(|(ix, _)| files[*ix]).collect();
            wrong.push(format!("{typed}: wanted {want}, got {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

fn paths(list: &'static str) -> Vec<&'static str> {
    list.lines().collect()
}
