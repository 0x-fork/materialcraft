//! Visibility conditions of exposed graph inputs.
//!
//! A condition is a small expression over the graph's input values, for example
//! `input["mode"] == 1 && !input.invert`. It reads inputs as `input.name` or `input["name"]`
//! and supports numbers, `true`, `false`, `!`, `&&`, `||`, comparisons, `+ - * /` and
//! parentheses. A value is true when it is not zero.
//!
//! Conditions this reader cannot evaluate (unknown syntax, missing inputs or non-finite arithmetic) count as
//! visible, so an input is never hidden by mistake.

/// Deepest nesting a condition may use; deeper text counts as unreadable.
const MAX_DEPTH: usize = 64;
/// Longest condition read; longer text counts as unreadable.
const MAX_LEN: usize = 4096;

/// Whether an input with condition `condition` is shown. `value` returns the current value of
/// an input by identifier, as a number.
pub fn visible(condition: &str, value: impl Fn(&str) -> Option<f64>) -> bool {
    let condition = condition.trim();
    if condition.is_empty() || condition.len() > MAX_LEN {
        return true;
    }
    let mut parser = Parser { text: condition.as_bytes(), at: 0, value: &value, depth: 0 };
    match parser.or() {
        Some(result) if parser.end() => result != 0.0,
        _ => true,
    }
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    value: &'a dyn Fn(&str) -> Option<f64>,
    depth: usize,
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn end(&mut self) -> bool {
        self.skip();
        self.at == self.text.len()
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        if self.text[self.at..].starts_with(token.as_bytes()) {
            self.at += token.len();
            true
        } else {
            false
        }
    }

    fn nested<T>(&mut self, inner: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let result = inner(self);
        self.depth -= 1;
        result
    }

    fn or(&mut self) -> Option<f64> {
        self.nested(|parser| {
            let mut left = parser.and()?;
            while parser.eat("||") {
                let right = parser.and()?;
                left = truth(left != 0.0 || right != 0.0);
            }
            Some(left)
        })
    }

    fn and(&mut self) -> Option<f64> {
        let mut left = self.not()?;
        while self.eat("&&") {
            let right = self.not()?;
            left = truth(left != 0.0 && right != 0.0);
        }
        Some(left)
    }

    fn not(&mut self) -> Option<f64> {
        self.skip();
        if self.text.get(self.at) == Some(&b'!') && self.text.get(self.at + 1) != Some(&b'=') {
            self.at += 1;
            return self.nested(|parser| parser.not().map(|value| truth(value == 0.0)));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Option<f64> {
        let left = self.sum()?;
        for (token, test) in [("==", f64::eq as fn(&f64, &f64) -> bool), ("!=", f64::ne), ("<=", f64::le), (">=", f64::ge), ("<", f64::lt), (">", f64::gt)] {
            if self.eat(token) {
                let right = self.sum()?;
                return Some(truth(test(&left, &right)));
            }
        }
        Some(left)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut left = self.product()?;
        loop {
            if self.eat("+") {
                left += self.product()?;
            } else if self.eat("-") {
                left -= self.product()?;
            } else {
                return left.is_finite().then_some(left);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut left = self.unary()?;
        loop {
            if self.eat("*") {
                left *= self.unary()?;
            } else if self.eat("/") {
                left /= self.unary()?;
            } else {
                return Some(left);
            }
        }
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat("-") {
            return self.nested(|parser| parser.unary().map(|value| -value));
        }
        self.atom().filter(|value| value.is_finite())
    }

    fn atom(&mut self) -> Option<f64> {
        self.skip();
        if self.eat("(") {
            let value = self.or()?;
            return self.eat(")").then_some(value);
        }
        if self.eat("true") {
            return Some(1.0);
        }
        if self.eat("false") {
            return Some(0.0);
        }
        if self.eat("input") {
            let name = if self.eat("[") {
                self.skip();
                let quote = *self.text.get(self.at)?;
                if quote != b'"' && quote != b'\'' {
                    return None;
                }
                self.at += 1;
                let start = self.at;
                while *self.text.get(self.at)? != quote {
                    self.at += 1;
                }
                let name = std::str::from_utf8(&self.text[start..self.at]).ok()?;
                self.at += 1;
                if !self.eat("]") {
                    return None;
                }
                name
            } else if self.eat(".") {
                let start = self.at;
                while self.text.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    self.at += 1;
                }
                std::str::from_utf8(&self.text[start..self.at]).ok().filter(|name| !name.is_empty())?
            } else {
                return None;
            };
            return (self.value)(name);
        }
        let start = self.at;
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            self.at += 1;
        }
        std::str::from_utf8(&self.text[start..self.at]).ok()?.parse().ok()
    }
}

fn truth(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::visible;

    fn inputs(name: &str) -> Option<f64> {
        match name {
            "mode" => Some(1.0),
            "count" => Some(3.0),
            "invert" => Some(0.0),
            _ => None,
        }
    }

    #[test]
    fn conditions_follow_the_input_values() {
        for (condition, shown) in [
            ("", true),
            ("input[\"mode\"] == 1", true),
            ("input.mode == 0", false),
            ("!input.invert", true),
            ("input.count > 2 && input.mode != 1", false),
            ("input.count >= 4 || input['mode'] == 1", true),
            ("(input.count * input.mode) >= 3", true),
            ("!(input.mode == 1 && input.count > 1)", false),
            ("false", false),
            ("input.invert", false),
        ] {
            assert_eq!(visible(condition, inputs), shown, "{condition}");
        }
    }

    #[test]
    fn undefined_ratios_keep_the_input_visible_before_comparison() {
        let condition = "input.mode / input.invert < 0";
        assert!(visible(condition, inputs));
        assert!(visible("input.invert / input.invert == 1", inputs));
        assert!(visible("1 / (1 / input.invert) > 0", inputs));
        assert!(!visible("input.mode / input.count < 0", inputs));
    }

    #[test]
    fn unreadable_conditions_keep_the_input_visible() {
        let deep = "(".repeat(200);
        for condition in ["input.missing == 1", "input[\"mode\" == 1", "mode ==", "input.mode == 1 )", deep.as_str()] {
            assert!(visible(condition, inputs), "{condition}");
        }
    }
}
