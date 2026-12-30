use tsrs_lsproto::{self as lsproto, Json};

use crate::harness::Project;

fn names(response: Option<Vec<lsproto::TypeHierarchyItem>>) -> Vec<String> {
    response.unwrap().into_iter().map(|item| item.name).collect()
}

#[test]
fn type_hierarchy() {
    let shapes = "export interface Named {}\nexport interface Shape extends Named {}\nexport class Base {}\n";
    let own = "import { Base as B, Shape } from './shapes';\nclass /*|*/Circle extends B implements Shape {}\n\
               class Small extends Circle {}\nconst Other = class extends Circle {};\nclass Alone {}\n";
    let project = Project::new(&[("shapes.ts", shapes), ("a.ts", own)]);
    let prepared: lsproto::TypeHierarchyPrepareResponse =
        project.typed(lsproto::TEXT_DOCUMENT_PREPARE_TYPE_HIERARCHY_INFO.method, "");
    let item = prepared.type_hierarchy_items.unwrap().remove(0);
    assert_eq!(item.name, "Circle");
    let extra = |item: &lsproto::TypeHierarchyItem| {
        format!(r#","item":{}"#, tsrs_core::json::marshal(&item.to_json()).unwrap())
    };
    let supertypes = |item: &lsproto::TypeHierarchyItem| {
        project
            .typed::<lsproto::TypeHierarchySupertypesResponse>(
                lsproto::TYPE_HIERARCHY_SUPERTYPES_INFO.method,
                &extra(item),
            )
            .type_hierarchy_items
    };
    let subtypes = |item: &lsproto::TypeHierarchyItem| {
        project
            .typed::<lsproto::TypeHierarchySubtypesResponse>(
                lsproto::TYPE_HIERARCHY_SUBTYPES_INFO.method,
                &extra(item),
            )
            .type_hierarchy_items
    };
    assert_eq!(names(subtypes(&item)), ["Small", "(anonymous class)"]);
    let above = supertypes(&item).unwrap();
    // The declaration, not the import.
    assert!(above.iter().all(|item| item.uri.ends_with("/shapes.ts")));
    assert_eq!(names(subtypes(&above[0])), ["Circle"]);
    assert_eq!(names(supertypes(&above[1])), ["Named"]);
    assert_eq!(names(subtypes(&above[1])), ["Circle"]);
    assert_eq!(names(Some(above)), ["Base", "Shape"]);
    project.close();
}
