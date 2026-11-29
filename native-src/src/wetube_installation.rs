//! Display-only install diagnostics. Never move or delete user directories.
use std::path::Path;
#[derive(Debug,PartialEq,Eq)]
pub enum Layout { Suite, Legacy, Custom }
impl Layout {
    pub fn label(&self)->&'static str { match self {Self::Suite=>"WFS Project installation",Self::Legacy=>"Legacy installation",Self::Custom=>"Custom / portable location"} }
}
fn named(path:&Path,expected:&str)->bool {path.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case(expected))}
pub fn classify(path:&Path)->Layout {
    if named(path,"WeTube Desktop") && path.parent().is_some_and(|p|named(p,"WFS Project")){Layout::Suite}
    else if named(path,"WeTube Desktop Native"){Layout::Legacy}
    else{Layout::Custom}
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn recognizes_suite_and_legacy_without_guessing(){
        assert_eq!(classify(Path::new("Programs/WFS Project/WeTube Desktop")),Layout::Suite);
        assert_eq!(classify(Path::new("Programs/wfs project/WETUBE DESKTOP")),Layout::Suite);
        assert_eq!(classify(Path::new("Programs/WeTube Desktop Native")),Layout::Legacy);
        assert_eq!(classify(Path::new("Programs/WFS Project")),Layout::Custom);
        assert_eq!(classify(Path::new("Programs/Other/WeTube Desktop")),Layout::Custom);
    }
    #[test] fn never_classifies_sibling_or_nested_directory_as_wetube(){
        for path in ["","/","WFS Project/WeNet Toolkit","WFS Project/WeTube Desktop/other","WFS Project Backup/WeTube Desktop"]{assert_eq!(classify(Path::new(path)),Layout::Custom);}
    }
}
