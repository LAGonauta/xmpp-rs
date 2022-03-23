use crate::Element;

pub trait Stanza {
    fn into_element(self, namespace: &str) -> Element;
}
