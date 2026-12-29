use super::*;

impl Row {
    fn destination(&self) -> Option<&'static str> {
        if self.locked {
            return None;
        }
        match self.kind {
            Kind::Header if self.key == "notebooks" => Some("root"),
            Kind::Note
                if self.key.strip_prefix("note:") == Some(self.id.as_str()) && editable(self) =>
            {
                Some("note")
            }
            Kind::Folder
                if !self.path.is_empty()
                    && self.key.strip_prefix("path:") == Some(self.path.as_str())
                    && self.id.is_empty() == self.rev.is_empty() =>
            {
                Some("notebook")
            }
            _ => None,
        }
    }

    /// 右键与拖放共用身份。隐式目录只有路径，可以接收或作为锚点，不能发起拖动。
    pub(super) fn move_ref(&self) -> Option<Value> {
        match self.destination()? {
            "root" => Some(json!({"kind":"root"})),
            kind => Some(json!({"kind":kind,"id":self.id,"rev":self.rev,"path":self.path})),
        }
    }
}
