//! Independent of playback and its saved queue. The room belongs to this window.
use crate::{Ui, color::color};
use rune::{Color, Tx};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Room {
    #[default]
    Ember,
    Stereo,
    Grove,
}

impl Room {
    pub const ALL: [Self; 3] = [Self::Ember, Self::Stereo, Self::Grove];
    pub fn name(self) -> &'static str {
        match self {
            Self::Ember => "Ember",
            Self::Stereo => "Stereo",
            Self::Grove => "Grove",
        }
    }

    /// The trailing edge, lit edge and paper label of a record.
    pub fn light(self) -> [Color; 3] {
        match self {
            Self::Ember => [[255, 40, 89], [255, 134, 44], [255, 242, 206]],
            Self::Stereo => [[94, 74, 255], [95, 161, 255], [205, 246, 255]],
            Self::Grove => [[0, 149, 126], [109, 222, 147], [249, 252, 172]],
        }
        .map(color)
    }

    /// The colours that drift behind the stage while music is on.
    pub fn field(self) -> [Color; 4] {
        let [far, near, _] = self.light();
        let deep = |c, amount| crate::color::mix(self.stage(), c, amount);
        [deep(far, 0.34), deep(near, 0.22), deep(far, 0.62), deep(near, 0.36)]
    }

    /// What the window and its sidebar are made of. Every room is equally black: rooms differ in
    /// their light, never in a tint of the dark.
    pub fn frame(self) -> Color {
        crate::tokens().bg
    }

    /// What a page is made of. The same black, so that a page needs no border to stand on it.
    pub fn stage(self) -> Color {
        crate::tokens().bg
    }
}

impl Ui {
    pub fn choose_room(&mut self, room: Room, tx: &mut Tx) {
        if self.room != room {
            self.room = room;
            self.retheme();
            self.storage().save(&**self.backend(), "room", &room);
            tx.haptic(rune::Haptic::Selection);
        }
    }
    pub fn show_welcome(&mut self) {
        self.welcome = true;
    }
}
