//! Just enough reading of the renderer's own SVG to find where things were drawn.

/// Scale and offset of an element, collected from the groups around it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}

impl Place {
    pub fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + self.scale * x, self.y + self.scale * y)
    }

    /// This place with an SVG `transform` applied inside it. Rotation is left out.
    fn with(self, transform: &str) -> Self {
        let mut place = self;
        for step in transform.split(')') {
            let Some((name, numbers)) = step.split_once('(') else { continue };
            let mut numbers = numbers.split([' ', ',']).filter_map(|n| n.parse::<f32>().ok());
            let first = numbers.next().unwrap_or(0.0);
            match name.trim() {
                "translate" => {
                    let y = numbers.next().unwrap_or(0.0);
                    (place.x, place.y) = place.point(first, y);
                }
                "scale" => place.scale *= first,
                _ => {}
            }
        }
        place
    }
}

/// One element, with the elements around it (outermost first).
pub(crate) struct Element<'a> {
    pub tag: &'a str,
    pub attrs: &'a str,
    /// Text directly inside, for `<text>`.
    pub text: &'a str,
    /// Bytes of the element: the whole of a `<text>`, else its opening tag.
    pub span: std::ops::Range<usize>,
    pub place: Place,
}

pub(crate) fn attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attrs;
    loop {
        let at = rest.find(name)?;
        let after = &rest[at + name.len()..];
        let starts = at == 0 || rest[..at].ends_with(char::is_whitespace);
        if let (true, Some(value)) = (starts, after.strip_prefix("=\"")) {
            return value.split('"').next();
        }
        rest = after;
    }
}

pub(crate) fn number<T: std::str::FromStr>(attrs: &str, name: &str) -> Option<T> {
    attr(attrs, name)?.parse().ok()
}

pub(crate) fn has_class(attrs: &str, class: &str) -> bool {
    attr(attrs, "class").is_some_and(|c| c.split_whitespace().any(|c| c == class))
}

/// Visit every element in drawing order together with the open groups around it.
pub(crate) fn walk<'a>(svg: &'a str, mut visit: impl FnMut(&Element<'a>, &[Element<'a>])) {
    let root = Place { scale: 1.0, x: 0.0, y: 0.0 };
    let mut open: Vec<Element<'a>> = Vec::new();
    let mut at = 0;
    while let Some(start) = svg[at..].find('<').map(|i| at + i) {
        let Some(end) = svg[start..].find('>').map(|i| start + i + 1) else {
            break;
        };
        at = end;
        let body = &svg[start + 1..end - 1];
        if let Some(name) = body.strip_prefix('/') {
            if open.last().is_some_and(|e| e.tag == name) {
                open.pop();
            }
            continue;
        }
        let closed = body.ends_with('/');
        let body = body.trim_end_matches('/');
        let (tag, attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let place = open.last().map_or(root, |e| e.place);
        let place = attr(attrs, "transform").map_or(place, |t| place.with(t));
        let mut element = Element { tag, attrs, text: "", span: start..end, place };
        if tag == "text" && !closed {
            let close = svg[end..].find("</text>").map_or(end, |i| end + i);
            element.text = &svg[end..close];
            element.span.end = (close + "</text>".len()).min(svg.len());
            at = element.span.end;
            visit(&element, &open);
            continue;
        }
        visit(&element, &open);
        if !closed {
            open.push(element);
        }
    }
}
