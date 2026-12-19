//! Follow-ups belong to this host, never a future owner of the same row.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputDelivery {
    Steer,
    Queue,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct FollowUp {
    pub text: String,
    pub images: Vec<(String, String)>,
    pub files: Vec<(String, String)>,
    pub token: String,
}
impl FollowUp {
    pub fn validate(&self) -> Result<(), String> {
        if self.token.is_empty()
            || self.token.len() > 128
            || !self
                .token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
        {
            return Err("Invalid follow-up token".into());
        }
        if self.text.trim().is_empty() && self.images.is_empty() && self.files.is_empty() {
            return Err("Empty follow-up".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct InputQueue(std::collections::VecDeque<FollowUp>);
impl InputQueue {
    pub fn push(&mut self, input: FollowUp) -> Result<(), String> {
        input.validate()?;
        if self.0.len() >= 8 || self.0.iter().any(|old| old.token == input.token) {
            return Err("Follow-up queue is full or token was already queued".into());
        }
        // Each op is already transport bounded. Also bound retained queue bytes.
        let size = |item: &FollowUp| {
            item.text.len()
                + item
                    .images
                    .iter()
                    .chain(item.files.iter())
                    .map(|(a, b)| a.len() + b.len())
                    .sum::<usize>()
        };
        if size(&input) + self.0.iter().map(size).sum::<usize>() > 64 * 1024 * 1024 {
            return Err("Follow-up queue byte budget exceeded".into());
        }
        self.0.push_back(input);
        Ok(())
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn pop(&mut self) -> Option<FollowUp> {
        self.0.pop_front()
    }
    pub fn remove(&mut self, token: &str) -> Option<FollowUp> {
        let at = self.0.iter().position(|input| input.token == token)?;
        self.0.remove(at)
    }
    pub fn snapshot(&self) -> serde_json::Value {
        serde_json::json!(self.0.iter().map(|input|serde_json::json!({"token":input.token,"text":input.text.chars().take(160).collect::<String>(),"attachments":input.images.len()+input.files.len()})).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(token: &str) -> FollowUp {
        FollowUp {
            text: "follow-up".into(),
            images: vec![],
            files: vec![],
            token: token.into(),
        }
    }
    #[test]
    fn queued_inputs_have_bounded_identity_order_and_explicit_removal() {
        let mut queue = InputQueue::default();
        queue.push(input("a")).unwrap();
        queue.push(input("b")).unwrap();
        assert!(queue.push(input("a")).is_err());
        assert_eq!(queue.remove("b").unwrap().token, "b");
        assert_eq!(queue.pop().unwrap().token, "a");
        assert!(queue.pop().is_none());
        for n in 0..8 {
            queue.push(input(&n.to_string())).unwrap();
        }
        assert!(queue.push(input("overflow")).is_err());
        assert_eq!(queue.snapshot().as_array().unwrap().len(), 8);
    }
}
