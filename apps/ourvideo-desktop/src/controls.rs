use super::*;
use EffectKind::*;
use egui::Slider;
use ourvideo_engine::OfxParamInfo;
pub const BUILTINS: [(EffectKind, &str); 7] = [
    (Glow, "Glow"),
    (GaussianBlur, "Gaussian Blur"),
    (DirectionalBlur, "Directional Blur"),
    (ColorCurves, "Color Curves"),
    (LutCube, "LUT Cube"),
    (Displacement, "Displacement"),
    (ChromaKey, "Chroma Key"),
];
pub fn effect(kind: EffectKind, plugin: Option<&OfxPluginInfo>) -> EffectInstance {
    let values = match kind {
        Glow => json!({"radius":12.,"threshold":0.6,"intensity":1.}),
        GaussianBlur => json!({"radius":6.}),
        DirectionalBlur => json!({"radius":10.,"angle":45.}),
        ColorCurves => json!({"gamma":1.,"contrast":1.,"brightness":0.}),
        LutCube => json!({"path":""}),
        Displacement => json!({"amountX":12.,"amountY":12.}),
        ChromaKey => json!({"color":[0.,1.,0.],"tolerance":0.2,"softness":0.1}),
        OfxPlugin => json!({}),
    };
    let mut fx = EffectInstance {
        id: uid(),
        kind,
        plugin_id: plugin.map(|p| p.plugin_id.clone()),
        enabled: kind != LutCube,
        locked_by: None,
        params: serde_json::from_value(values).unwrap(),
    };
    if let Some(p) = plugin {
        for d in &p.params {
            fx.params.insert(
                d.name.clone(),
                match d.param_type {
                    3 => json!(d.default_val),
                    2 => json!(d.default_val[0] != 0.),
                    _ => json!(d.default_val[0]),
                },
            );
        }
    }
    fx
}
fn rgba(ui: &mut Ui, val: &mut Value) {
    if let Some(hex) = val.as_str() {
        if let Ok(c) = Color::from_hex(hex) {
            let mut rgb = [c.r(), c.g(), c.b()];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                *val = json!(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]));
            }
        }
    } else if let Some(v) = val.as_array() {
        let mut a = [1f32; 4];
        for (x, y) in a.iter_mut().zip(v) {
            *x = y.as_f64().unwrap_or(1.) as f32;
        }
        if ui.color_edit_button_rgba_unmultiplied(&mut a).changed() {
            *val = json!(&a[..v.len().min(4)]);
        }
    }
}
fn field(
    ui: &mut Ui,
    key: &str,
    v: &mut Value,
    desc: Option<&OfxParamInfo>,
    control: Option<&EssentialControl>,
) {
    let label = desc
        .map(|d| d.label.as_str())
        .or_else(|| control.map(|c| c.label.as_str()))
        .unwrap_or(key);
    ui.push_id(key, |ui| {
        ui.label(label);
        if let Some(options) = control.and_then(|c| c.options.as_ref()) {
            ComboBox::from_id_salt("choices")
                .selected_text(v.as_str().unwrap_or_default())
                .show_ui(ui, |ui| {
                    for o in options {
                        ui.selectable_value(v, json!(o), o);
                    }
                });
        } else if desc.is_some_and(|d| d.param_type == 3)
            || control.is_some_and(|c| c.control_type == EssentialControlType::Color)
            || matches!(key, "color" | "keyColor")
            || v.as_str()
                .is_some_and(|v| Color::from_hex(v).is_ok() && v.starts_with('#'))
        {
            rgba(ui, v);
        } else {
            match v {
                Value::String(t) => {
                    ui.text_edit_singleline(t);
                }
                Value::Bool(b) => {
                    ui.checkbox(b, "Enabled");
                }
                Value::Number(n) => {
                    let mut x = n.as_f64().unwrap_or_default();
                    let (min, max) = match key {
                        "radius" | "length" => (0., 128.),
                        "angle" => (-180., 180.),
                        "brightness" => (-1., 1.),
                        "gamma" | "contrast" | "intensity" => (0., 4.),
                        "threshold" | "tolerance" | "softness" => (0., 1.),
                        "amountX" | "amountY" => (-200., 200.),
                        _ => (0., 100.),
                    };
                    let min = desc
                        .map(|d| d.min_val[0])
                        .or_else(|| control.and_then(|c| c.min))
                        .unwrap_or(min);
                    let max = desc
                        .map(|d| d.max_val[0])
                        .or_else(|| control.and_then(|c| c.max))
                        .unwrap_or(max);
                    let mut slider =
                        Slider::new(&mut x, min..=max).clamping(egui::SliderClamping::Edits);
                    if desc.is_some_and(|d| d.param_type == 1) {
                        slider = slider.integer();
                    }
                    if ui.add(slider).changed() {
                        *v = json!(x);
                    }
                }
                Value::Array(a) => {
                    ui.horizontal_wrapped(|ui| {
                        for y in a {
                            if let Some(mut x) = y.as_f64()
                                && ui.add(DragValue::new(&mut x).speed(0.1)).changed()
                            {
                                *y = json!(x);
                            }
                        }
                    });
                }
                _ => {
                    ui.weak(v.to_string());
                }
            }
        }
    });
}
impl Studio {
    pub fn controls(&mut self, ui: &mut Ui, s: &SceneIr, c: &Composition) {
        title(ui, "Effect Controls");
        let Some(l) = c.find_layer(&self.ed.selected) else {
            ui.weak("Select a layer");
            return;
        };
        ui.horizontal(|ui| {
            ui.colored_label(GOLD, &l.name);
            if l.locked {
                ui.weak("Locked");
            }
        });
        egui::ScrollArea::vertical().id_salt("properties").show(ui,|ui|{
            ui.add_enabled_ui(!l.locked,|ui|{
                ui.add_space(6.);
                label(ui,"TRANSFORM");
                ui.add_space(4.);
                egui::Grid::new("transform").num_columns(4).min_col_width(12.).spacing([6.,6.]).show(ui,|ui|{
                    for p in PROPS{
                        let f=self.ed.frame;
                        let active=p.track(l,0).at(f).is_some();
                        let (r,response)=ui.allocate_exact_size(Vec2::splat(20.),Sense::click());
                        let q=r.center();
                        ui.painter().add(egui::Shape::convex_polygon([Vec2::X,Vec2::Y,-Vec2::X,-Vec2::Y].map(|v|q+v*5.).to_vec(),if active{GOLD}else{Color::TRANSPARENT},Stroke::new(1.2_f32,if active||response.hovered(){GOLD}else{DIM})));
                        let key=response.on_hover_text("Set keyframe").clicked();
                        if ui.selectable_label(self.ed.prop==p,format!("{p:?}")).clicked(){self.ed.prop=p;self.ed.graph=true;}
                        let mut value=p.value(l,f);
                        let old=value;
                        ui.horizontal(|ui|{
                            for n in &mut value[..if p.vector(l).is_some(){2}else{1}]{
                                ui.add(DragValue::new(n).speed(0.5).max_decimals(2));
                            }
                        });
                        if value!=old || key{
                            self.op(s,p.set(c,l,f,value,key));
                            if key{self.ed.pick(p,f,false);}
                        }
                        if l.is_property_human_locked(p.path()){
                            if ui.button(Text::new("H").color(GOLD)).on_hover_text("Unlock property").clicked(){
                                self.op(s,CommandOp::SetPropertyLock{comp_id:c.id.clone(),layer_id:l.id.clone(),property_path:p.path().into(),locked_by:None});
                            }
                        }else{ui.label("");}
                        ui.end_row();
                    }
                });
                section_divider(ui);
                ui.horizontal(|ui|{
                    label(ui,"EFFECTS");
                    let mut add=None;
                    ui.menu_button("+  Add effect",|ui|{
                        for (kind,name) in BUILTINS{if ui.button(name).clicked(){add=Some(effect(kind,None));ui.close_menu();}}
                        for info in &self.rt.plugins{if ui.button(format!("OFX   {}",info.label)).clicked(){add=Some(effect(OfxPlugin,Some(info)));ui.close_menu();}}
                    });
                    if let Some(effect)=add{self.op(s,CommandOp::UpsertEffect{comp_id:c.id.clone(),layer_id:l.id.clone(),effect});}
                });
                ui.add_space(4.);
                if l.effects.is_empty(){ui.weak(format!("7 built-in   /   {} OpenFX",self.rt.plugins.len()));}
                for old in &l.effects{
                    let mut fx=old.clone();
                    let plugin=self.rt.plugins.iter().find(|p|Some(&p.plugin_id)==fx.plugin_id.as_ref());
                    let name=plugin.map(|p|p.label.as_str()).or_else(||BUILTINS.iter().find(|v|v.0==fx.kind).map(|v|v.1)).unwrap_or("Missing OpenFX");
                    ui.push_id(&old.id,|ui|{
                        ui.checkbox(&mut fx.enabled,name);
                        if fx.kind==LutCube{ui.small("Enter .cube path, then enable");}
                        for (key,v) in &mut fx.params{field(ui,key,v,plugin.and_then(|p|p.params.iter().find(|d|&d.name==key)),None);}
                    });
                    if &fx!=old{self.op(s,CommandOp::UpsertEffect{comp_id:c.id.clone(),layer_id:l.id.clone(),effect:fx});}
                }
                section_divider(ui);
                label(ui,"ESSENTIAL CONTROLS");
                ui.add_space(4.);
                if let Some(old)=&l.text_spec{
                    let mut t=old.clone();
                    ui.text_edit_multiline(&mut t.text);
                    ui.add_space(4.);
                    ui.horizontal(|ui|{
                        ui.label("Size");ui.add(DragValue::new(&mut t.font_size).range(1. ..=2500.));
                        ui.color_edit_button_rgba_unmultiplied(&mut t.color_rgba);
                    });
                    if &t!=old{self.op(s,CommandOp::SetTextContent{comp_id:c.id.clone(),layer_id:l.id.clone(),text:t.text,font_size:Some(t.font_size),color_rgba:Some(t.color_rgba)});}
                }
                if let Some(color)=l.solid_color_rgba{
                    let mut new=color;
                    if ui.color_edit_button_rgba_unmultiplied(&mut new).changed(){
                        self.edit_layer(s,c,l,|a| {
                            a.solid_color_rgba=Some(new);
                            a.property_locks.insert("solid_color_rgba".into(), LockOwner::Human);
                        });
                    }
                }
                if let Some(sh)=&l.shape_spec{
                    let mut new=sh.clone();
                    ui.horizontal(|ui|{ui.color_edit_button_rgba_unmultiplied(&mut new.fill_rgba);for n in &mut new.size{ui.add(DragValue::new(n));}});
                    if &new!=sh{
                        self.edit_layer(s,c,l,|a| {
                            a.shape_spec=Some(new);
                            a.property_locks.insert("shape_spec".into(), LockOwner::Human);
                        });
                    }
                }
                for control in s.essential_controls.iter().filter(|v|v.target_layer_id==l.id){
                    let mut v=control.value.clone();
                    field(ui,&control.id,&mut v,None,Some(control));
                    if v!=control.value{self.op(s,CommandOp::SetEssentialControlValue{control_id:control.id.clone(),value:v});}
                }
                if let Some(spec)=&l.smart_precomp{
                    ui.horizontal(|ui|{
                        ui.colored_label(TEAL,&spec.template_id);
                        if ui.button("Bake").clicked(){
                            let _=self.rt.jobs.send(BakeTask::Bake(c.id.clone(),l.id.clone(),request(c,spec)));self.status="Baking".into();
                        }
                    });
                    for (k,old) in &spec.props{
                        if s.essential_controls.iter().any(|a|a.target_layer_id==l.id && a.target_path.ends_with(&format!("props.{k}"))){continue;}
                        let mut v=old.clone();field(ui,k,&mut v,None,None);
                        if &v!=old{self.op(s,CommandOp::SetSmartPrecompProps{comp_id:c.id.clone(),layer_id:l.id.clone(),props_patch:[(k.clone(),v)].into()});}
                    }
                }
                section_divider(ui);
                ui.horizontal(|ui|{
                    label(ui,"MASKS");
                    if ui.button("+  Pen").clicked(){
                        self.ed.pen=true;self.mask_index=l.masks.len();
                        self.op(s,canvas::mask_op(c,l,canvas::new_mask(self.mask_index)));
                    }
                });
                ui.add_space(4.);
                for (i,old) in l.masks.iter().enumerate(){
                    ui.push_id(&old.id,|ui|{
                        let mut mask=old.clone();
                        ui.horizontal(|ui|{
                            if ui.selectable_label(self.mask_index==i,&mask.name).clicked(){self.mask_index=i;self.ed.pen=true;}
                            ComboBox::from_id_salt("mode").selected_text(format!("{:?}",mask.mode)).show_ui(ui,|ui|{
                                for m in [MaskMode::Add,MaskMode::Subtract,MaskMode::Intersect,MaskMode::None]{ui.selectable_value(&mut mask.mode,m,format!("{m:?}"));}
                            });
                        });
                        ui.horizontal(|ui|{ui.checkbox(&mut mask.inverted,"Inverted");ui.add_enabled(mask.vertices.len()>=3,egui::Checkbox::new(&mut mask.closed,"Closed"));});
                        ui.add(Slider::new(&mut mask.feather_px,0. ..=200.).text("Feather"));
                        if &mask!=old{self.op(s,canvas::mask_op(c,l,mask));}
                    });
                }
                if self.ed.pen{ui.small("Click to place points. Drag handles to curve. Click the first point to close.");}
            });
        });
    }
}
