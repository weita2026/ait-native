//! Borrowed views of the single packaged current-template resource.

use crate::team_template_resources::{templates, Group, Pairs};

pub(crate) fn profiles() -> Result<Pairs<'static>, String> {
    Ok(templates()?.pairs(Group::Industry))
}
pub(crate) fn catalog() -> Result<Pairs<'static>, String> {
    Ok(templates()?.pairs(Group::Catalog))
}
pub(crate) fn roles() -> Result<Pairs<'static>, String> {
    Ok(templates()?.specialists())
}
pub(crate) fn references() -> Result<Pairs<'static>, String> {
    Ok(templates()?.pairs(Group::Reference))
}
