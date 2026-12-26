use super::*;

const POINTS: &str =
    "<vertex x='0' y='0' z='0'/><vertex x='1' y='0' z='0'/><vertex x='0' y='1' z='0'/>";

fn model(resources: &str) -> Vec<u8> {
    let xml = format!(
        "<model><resources>{resources}</resources><build><item objectid='1'/></build></model>"
    );
    testdata::archive(&[("3D/3dmodel.model", xml.as_bytes())])
}

fn object(id: u32, points: &str, triangles: &str) -> String {
    format!("<object id='{id}'><mesh><vertices>{points}</vertices><triangles>{triangles}</triangles></mesh></object>")
}

#[test]
fn a_mesh_past_the_node_bound_opens() {
    // One row more than the million nodes one document may keep, in more text than the 64 MiB of other XML.
    let count = 1_000_001;
    let rows =
        "<triangle v1='0' v2='1' v3='2' paint_supports='44444444444444444444'/>".repeat(count);
    assert!(rows.len() > 64 * 1024 * 1024);
    let parsed = parse("3mf", &model(&object(1, POINTS, &rows))).unwrap();
    assert_eq!(parsed.triangles.len(), count);
    let count = 250_001;
    let row = "<triangle><v1>0</v1><v2>1</v2><v3>2</v3></triangle>";
    let start = &testdata::AMF[..testdata::AMF.find("<triangle>").unwrap()];
    let amf = format!(
        "{start}{}</volume></mesh></object></amf>",
        row.repeat(count)
    );
    assert_eq!(parse("amf", amf.as_bytes()).unwrap().triangles.len(), count);
}

#[test]
fn a_row_leaves_no_node_and_no_charge() {
    let kept = |rows: usize| {
        let points = POINTS.repeat(rows);
        let faces = "<triangle v1='0' v2='1' v3='2' paint_supports='4'/>".repeat(rows);
        let xml = format!("<model>{}</model>", object(1, &points, &faces));
        let face = |_: &xml::Document, _| {
            Ok(Triangle {
                vertices: [0, 1, 2],
                colors: [None; 3],
                material: None,
            })
        };
        let mut budget = xml::Budget::new();
        let (doc, points, faces) = mesh_rows::read(
            xml.as_bytes(),
            &mut budget,
            "triangles",
            |_, _, _| Ok(()),
            face,
        )
        .unwrap();
        assert_eq!(points.values().map(|l| l.count).sum::<usize>(), 3 * rows);
        assert_eq!(faces.values().map(|l| l.count).sum::<usize>(), rows);
        (doc.nodes.len(), budget.remaining)
    };
    assert_eq!(kept(1).0, 5);
    assert_eq!(kept(1), kept(1000));
}

#[test]
fn rows_wait_for_later_vertices_and_materials() {
    let xml = "<object id='1' pid='5' pindex='1'><mesh><triangles><triangle v1='0' v2='1' v3='2'/>\
        <triangle v1='2' v2='1' v3='0' pid='6' p1='0' p2='1'/></triangles><vertices>";
    let rest =
        "</vertices></mesh></object><basematerials id='5'><base name='A' displaycolor='#010101'/>\
        <base name='B' displaycolor='#020202'/></basematerials><colorgroup id='6'>\
        <color color='#030303'/><color color='#040404'/></colorgroup>";
    let parsed = parse("3mf", &model(&format!("{xml}{POINTS}{rest}"))).unwrap();
    let grey = |v| Some([v, v, v, 255]);
    let [first, second] = &parsed.triangles[..] else {
        panic!("two triangles")
    };
    assert_eq!((first.colors, first.material), ([grey(2); 3], Some(1)));
    assert_eq!(
        (second.colors, second.material),
        ([grey(3), grey(4), grey(3)], Some(2))
    );
}

#[test]
fn a_bad_row_refuses_only_the_mesh_that_is_built() {
    let good = object(1, POINTS, "<triangle v1='0' v2='1' v3='2'/>");
    let points = "<vertex x='0' y='0'/><vertex x='0'/>";
    let bad = |id| object(id, points, "<triangle v1='0'/>");
    assert_eq!(
        parse("3mf", &model(&(good + &bad(2))))
            .unwrap()
            .triangles
            .len(),
        1
    );
    assert_eq!(
        parse("3mf", &model(&bad(1))).unwrap_err(),
        "missing XML attribute z"
    );
}

#[test]
fn a_row_inside_a_row_adds_nothing() {
    let nested = format!("<vertex x='9' y='9' z='9'><vertices>{POINTS}</vertices></vertex>");
    let points = format!("{POINTS}{nested}");
    let parsed = parse(
        "3mf",
        &model(&object(1, &points, "<triangle v1='0' v2='1' v3='3'/>")),
    )
    .unwrap();
    assert_eq!(parsed.vertices.len(), 4);
    assert_eq!(parsed.vertices[3].position, [9., 9., 9.]);
}
