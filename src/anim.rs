#[derive(Clone, Copy)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
}

impl Spring {
    pub fn new(v: f32) -> Self {
        Self { pos: v, vel: 0.0, target: v }
    }

    pub fn set(&mut self, t: f32) {
        self.target = t;
    }

    pub fn snap(&mut self, v: f32) {
        self.pos = v;
        self.target = v;
        self.vel = 0.0;
    }

    pub fn step(&mut self, dt: f32, stiffness: f32, ratio: f32) -> bool {
        if self.settled() {
            self.pos = self.target;
            self.vel = 0.0;
            return false;
        }
        let damping = 2.0 * stiffness.sqrt() * ratio;
        let mut t = dt.min(0.05);
        while t > 0.0 {
            let h = t.min(1.0 / 240.0);
            let force = -stiffness * (self.pos - self.target) - damping * self.vel;
            self.vel += force * h;
            self.pos += self.vel * h;
            t -= h;
        }
        true
    }

    fn settled(&self) -> bool {
        let scale = self.target.abs().max(1.0);
        (self.pos - self.target).abs() < 0.002 * scale && self.vel.abs() < 0.02 * scale
    }
}

pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
