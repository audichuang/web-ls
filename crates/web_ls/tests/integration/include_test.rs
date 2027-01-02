//! An `include` whose first wildcard is directly below the root of the disk.

use tsrs_core::tspath::ComparePathsOptions;
use tsrs_tsoptions::wildcarddirectories::get_wildcard_directories;
use tsrs_vfs::vfsmatch::get_base_paths;

use crate::harness::Project;
use crate::vue_test::{current_errors, errors};

const CODE: &str = "/*|*/const count: number = outside;\n";

fn project(include: &str) -> Project {
    let config = format!(r#"{{"compilerOptions":{{"noLib":true}},"include":["{include}"]}}"#);
    Project::new(&[
        ("tsconfig.json", r#"{"files":[]}"#),
        ("app/tsconfig.json", &config),
        ("app/a.ts", CODE),
        ("other/x.ts", "declare const outside: string;"),
    ])
}

#[test]
fn files_of_the_project() {
    for (include, expected) in [
        ("/**/*.ts", "2304 outside"),
        ("../../**/*.ts", "2304 outside"),
        ("../**/*.ts", "2322 count"),
        ("/p/**/*.ts", "2322 count"),
        ("/p", "2322 count"),
        ("/", "2322 count"),
        ("../..", "2322 count"),
    ] {
        assert_eq!(errors(project(include)), [expected], "{include}");
    }
}

#[test]
fn new_file() {
    let project = project("/**/*.ts");
    assert_eq!(current_errors(&project), ["2304 outside"]);
    project.change_on_disk("app/new.ts", Some("declare const outside: boolean;"));
    assert_eq!(errors(project), ["2322 count"]);
}

/// The directories that are read and those that are watched, with `*` if that includes the ones below.
#[test]
fn directories() {
    for (directory, include, read, watched) in [
        ("/proj", "/**/*.ts", None, "/proj*"),
        ("/proj", "../**/*.ts", None, "/proj*"),
        ("/proj", "/a*/x.ts", None, "/proj*"),
        ("/proj", "/*.ts", None, "/proj"),
        ("/proj", "/", Some("/"), "/*"),
        ("/proj", "/other/**/*.ts", Some("/other"), "/other*"),
        ("/proj", "/other/*.ts", Some("/other"), "/other"),
        ("/proj/app", "../**/*.ts", Some("/proj"), "/proj*"),
        ("/", "/**/*.ts", None, "/*"),
        ("C:/proj", "C:/**/*.ts", None, "C:/proj*"),
        ("C:/proj", "../**/*.ts", None, "C:/proj*"),
        ("C:/proj", "D:/*.ts", None, "C:/proj"),
        ("C:/proj", "C:/", Some("C:/"), "C:/*"),
        ("C:/proj", "C:/other/**/*.ts", Some("C:/other"), "C:/other*"),
        ("//server/share/proj", "//server/**/*.ts", None, "//server/share/proj*"),
        ("//server/share/proj", "../**/*.ts", Some("//server/share"), "//server/share*"),
    ] {
        let mut expected = vec![directory];
        expected.extend(read);
        assert_eq!(get_base_paths(directory, &[include], true), expected, "{include}");

        let options = ComparePathsOptions {
            current_directory: directory.to_string(),
            use_case_sensitive_file_names: true,
        };
        let directories = get_wildcard_directories(&[include.to_string()], &[], &options)
            .expect("there is an include");
        let directories: Vec<String> = directories
            .iter()
            .map(|(path, recursive)| format!("{path}{}", if *recursive { "*" } else { "" }))
            .collect();
        assert_eq!(directories, [watched], "{include}");
    }
}
