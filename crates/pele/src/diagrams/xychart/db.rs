use crate::js;
use crate::regex;

pub enum XAxis {
    Band { categories: Vec<String> },
    Linear { min: f64, max: f64 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Line,
    Bar,
}

pub struct Plot {
    pub kind: Kind,
    pub title: String,
    // The value at each place on the x axis. A category with no value has `None`.
    pub data: Vec<Option<f64>>,
    pub point_labels: Option<Vec<String>>,
}

pub struct XyChart {
    pub title: Option<String>,
    pub acc_title: Option<String>,
    pub acc_descr: Option<String>,
    pub horizontal: Option<bool>,
    pub x_axis: XAxis,
    pub x_title: String,
    pub y_title: String,
    pub y_min: f64,
    pub y_max: f64,
    has_set_x_axis: bool,
    // False while the y range comes from the data and not from a `y-axis` statement.
    pub has_set_y_axis: bool,
    pub plots: Vec<Plot>,
}

impl XyChart {
    pub fn new(title: Option<String>) -> Self {
        XyChart {
            title,
            acc_title: None,
            acc_descr: None,
            horizontal: None,
            x_axis: XAxis::Band { categories: Vec::new() },
            x_title: String::new(),
            y_title: String::new(),
            y_min: f64::INFINITY,
            y_max: f64::NEG_INFINITY,
            has_set_x_axis: false,
            has_set_y_axis: false,
            plots: Vec::new(),
        }
    }

    pub fn set_orientation(&mut self, orientation: &str) {
        self.horizontal = Some(orientation == "horizontal");
    }

    pub fn set_x_axis_title(&mut self, title: &str) {
        self.x_title = js::trim(title).into();
    }

    pub fn set_x_axis_range(&mut self, min: f64, max: f64) {
        self.x_axis = XAxis::Linear { min, max };
        self.has_set_x_axis = true;
    }

    pub fn set_x_axis_band(&mut self, categories: Vec<String>) {
        self.x_axis = XAxis::Band { categories: categories.iter().map(|c| js::trim(c).to_string()).collect() };
        self.has_set_x_axis = true;
    }

    pub fn set_y_axis_title(&mut self, title: &str) {
        self.y_title = js::trim(title).into();
    }

    pub fn set_y_axis_range(&mut self, min: f64, max: f64) {
        (self.y_min, self.y_max) = (min, max);
        self.has_set_y_axis = true;
    }

    fn plot_data(&mut self, mut values: Vec<f64>) -> Vec<Option<f64>> {
        if values.is_empty() {
            return Vec::new();
        }
        // The first series fixes the x range when no x-axis statement did.
        if !self.has_set_x_axis {
            self.set_x_axis_range(1.0, values.len() as f64);
        }
        if let XAxis::Band { categories } = &self.x_axis {
            values.truncate(categories.len());
        }
        if !self.has_set_y_axis {
            for &value in &values {
                if value < self.y_min {
                    self.y_min = value;
                }
                if value > self.y_max {
                    self.y_max = value;
                }
            }
        }
        match &self.x_axis {
            XAxis::Band { categories } => (0..categories.len()).map(|i| values.get(i).copied()).collect(),
            XAxis::Linear { .. } => values.into_iter().map(Some).collect(),
        }
    }

    pub fn add_plot(&mut self, kind: Kind, title: &str, data: Vec<(f64, String)>) {
        let values = data.iter().map(|(value, _)| *value).collect();
        let plot_data = self.plot_data(values);
        // Mermaid accepts labels on the points of a bar series and ignores them.
        let labelled = kind == Kind::Line && data.iter().any(|(_, label)| !js::trim(label).is_empty());
        let point_labels = labelled.then(|| data.iter().map(|(_, label)| js::trim(label).to_string()).collect());
        self.plots.push(Plot { kind, title: js::trim(title).into(), data: plot_data, point_labels });
    }

    pub fn set_acc_title(&mut self, text: &str) {
        self.acc_title = Some(js::trim_start(text).into());
    }

    pub fn set_acc_description(&mut self, text: &str) {
        self.acc_descr = Some(regex!(format!(r"\n[{}]+", js::SPACE)).replace_all(text, "\n").into_owned());
    }
}
