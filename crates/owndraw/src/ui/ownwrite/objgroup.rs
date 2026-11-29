//! Mehrfachauswahl von Objekten: Ausrichten, Verteilen und Gruppieren.

use super::{Edit, Writer};
use owndraw_core::ownwrite::{frames, Anchor, HAlign, VAlignF};

impl Writer {
    /// Alle gewählten Objekte (das erste ist das „Haupt“-Objekt), nur vorhandene.
    pub fn sel_frames(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.sel_frame().into_iter().collect();
        for id in &self.frame_extra {
            if self.d.frames.contains_key(id) && !v.contains(id) {
                v.push(*id);
            }
        }
        v
    }

    /// Lage (Seite, x, y, Breite, Höhe) eines Objekts im Satz.
    fn frame_rect(&mut self, id: u32) -> Option<(usize, [f32; 4])> {
        let (pi, fb) = self.layout().frame_box(id)?;
        Some((pi, [fb.r.x, fb.r.y, fb.r.w, fb.r.h]))
    }

    /// Stellt die Lage von `id` auf „Abstand von links/oben“ um und liefert (x, y), die den Rahmen an die Stelle
    /// (`at`) setzen würden. Vorher muss `begin` gelaufen sein.
    fn to_from_at(&mut self, id: u32, at: [f32; 2], cur: [f32; 2]) -> Option<()> {
        {
            let f = self.d.frames.get_mut(&id)?;
            if f.anchor == Anchor::AsChar {
                return None;
            }
            f.halign = HAlign::From;
            f.valign = VAlignF::From;
        }
        self.relayout();
        let r1 = self.frame_rect(id)?.1;
        let f = self.d.frames.get_mut(&id)?;
        // Rahmenlage bei x = f.x ist r1.x; gewünscht ist cur + (at - cur)
        f.x += at[0] - r1[0];
        f.y += at[1] - r1[1];
        let _ = cur;
        Some(())
    }

    /// Objekte ausrichten (`modus` wie [`frames::align_deltas`]). Bei einem Objekt: an der Seite (Absatz) ausrichten.
    /// Liefert eine Meldung, wenn nichts getan werden konnte.
    pub fn align_objects(&mut self, modus: i32, now: f64) -> Result<(), &'static str> {
        let ids = self.sel_frames();
        if ids.len() < 2 {
            let al_h = [HAlign::Left, HAlign::Center, HAlign::Right];
            let al_v = [VAlignF::Top, VAlignF::Center, VAlignF::Bottom];
            if self.sel_frame().and_then(|id| self.d.frames.get(&id)).is_some_and(|f| f.anchor == Anchor::AsChar) && modus >= 3 {
                return Err("Ein Objekt „Als Zeichen“ steht in der Zeile; es lässt sich nur waagerecht ausrichten.");
            }
            self.edit_frame(now, |f| {
                if modus < 3 {
                    f.halign = al_h[modus.clamp(0, 2) as usize];
                } else {
                    f.valign = al_v[(modus - 3).clamp(0, 2) as usize];
                }
            });
            return Ok(());
        }
        let mut rs = Vec::new();
        let mut page = None;
        for id in &ids {
            let Some((pi, r)) = self.frame_rect(*id) else { continue };
            if page.is_some_and(|p| p != pi) {
                return Err("Die gewählten Objekte stehen auf verschiedenen Seiten.");
            }
            page = Some(pi);
            rs.push((*id, r));
        }
        let rects: Vec<[f32; 4]> = rs.iter().map(|(_, r)| *r).collect();
        let d = frames::align_deltas(&rects, modus);
        self.begin(Edit::Other, now);
        for ((id, r), d) in rs.iter().zip(d) {
            if d[0].abs() > 0.01 || d[1].abs() > 0.01 {
                self.to_from_at(*id, [r[0] + d[0], r[1] + d[1]], [r[0], r[1]]);
            }
        }
        self.changed(now);
        Ok(())
    }

    /// Objekte gleichmäßig verteilen (ab drei gewählten Objekten, relativ zueinander).
    pub fn distribute_objects(&mut self, senkrecht: bool, now: f64) -> Result<(), &'static str> {
        let ids = self.sel_frames();
        if ids.len() < 3 {
            return Err("Zum Verteilen müssen mindestens drei Objekte gewählt sein (Umschalt+Klick). Eine Verteilung relativ zur Seite gibt es nicht.");
        }
        let mut rs = Vec::new();
        let mut page = None;
        for id in &ids {
            let Some((pi, r)) = self.frame_rect(*id) else { continue };
            if page.is_some_and(|p| p != pi) {
                return Err("Die gewählten Objekte stehen auf verschiedenen Seiten.");
            }
            page = Some(pi);
            rs.push((*id, r));
        }
        let rects: Vec<[f32; 4]> = rs.iter().map(|(_, r)| *r).collect();
        let Some(d) = frames::distribute_deltas(&rects, senkrecht) else { return Err("Zum Verteilen müssen mindestens drei Objekte gewählt sein.") };
        self.begin(Edit::Other, now);
        for ((id, r), d) in rs.iter().zip(d) {
            if d.abs() > 0.01 {
                let at = if senkrecht { [r[0], r[1] + d] } else { [r[0] + d, r[1]] };
                self.to_from_at(*id, at, [r[0], r[1]]);
            }
        }
        self.changed(now);
        Ok(())
    }
}
