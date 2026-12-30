use crate::{catalog::{load_catalog,ModelFamily,ModelVariant},chat::LocalEngine,
 database::{Chat,Database,Message},hardware::{inspect,HardwareReport},
 models::{download_model,DownloadEvent}};
use eframe::egui;
use std::{path::PathBuf,sync::mpsc::{self,Receiver}};
use uuid::Uuid;

fn app_root() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(dir) = exe_dir {
        if dir.join("catalog").exists() { return dir; }
    }
    if cwd.join("catalog").exists() { return cwd; }
    std::env::current_exe().ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or(cwd)
}

#[derive(PartialEq)] enum Page {Chats,Tester,Settings,Catalog}

pub struct LocalMindApp {
 page:Page, db:Option<Database>, chats:Vec<Chat>, selected:Option<String>,
 messages:Vec<Message>, catalog:Vec<ModelFamily>, input:String, new_title:String,
 show_new:bool, hardware:Option<HardwareReport>, dark:bool, language:String,
 model_dir:PathBuf, download_rx:Option<Receiver<DownloadEvent>>, download_status:String,
 download_done:u64, download_total:Option<u64>, notice:String,
 pending_reply:Option<(Receiver<String>,String)>,
}

impl LocalMindApp {
 pub fn new(cc:&eframe::CreationContext<'_>)->Self {
  let data=dirs::data_local_dir().unwrap_or_else(||PathBuf::from(".")).join("LocalMind");
  let _=std::fs::create_dir_all(&data);
  let db=Database::open(&data.join("localmind.sqlite")).ok();
  let chats=db.as_ref().and_then(|d|d.chats().ok()).unwrap_or_default();
  let catalog=load_catalog(&app_root().join("catalog").join("models.json")).unwrap_or_default();
  let model_dir=data.join("models"); let _=std::fs::create_dir_all(&model_dir);
  let app=Self{page:Page::Tester,db,chats,selected:None,messages:vec![],catalog,input:String::new(),
   new_title:"Новый чат".into(),show_new:false,hardware:None,dark:true,language:"Русский".into(),
   model_dir,download_rx:None,download_status:"Нет активных загрузок".into(),download_done:0,
   download_total:None,notice:String::new(),pending_reply:None};
  app.apply_theme(&cc.egui_ctx); app
 }
 fn apply_theme(&self,ctx:&egui::Context){ctx.set_visuals(if self.dark{egui::Visuals::dark()}else{egui::Visuals::light()});}
 fn refresh_chats(&mut self){self.chats=self.db.as_ref().and_then(|d|d.chats().ok()).unwrap_or_default();}
 fn select(&mut self,id:String){self.selected=Some(id.clone());self.messages=self.db.as_ref()
   .and_then(|d|d.messages(&id).ok()).unwrap_or_default();}
 fn create_chat(&mut self,model:String){
  let id=Uuid::new_v4().to_string();let title=if self.new_title.trim().is_empty(){"Новый чат"}else{self.new_title.trim()};
  if let Some(db)=&self.db{if db.create_chat(&id,title,&model).is_ok(){self.refresh_chats();self.select(id);}}
 }
 fn send(&mut self){
  let prompt=self.input.trim().to_string();if prompt.is_empty(){return;}
  let Some(id)=self.selected.clone() else{return;};
  let Some(chat)=self.chats.iter().find(|c|c.id==id).cloned() else{return;};
  let Some(model)=self.catalog.iter().flat_map(|f|f.variants.iter()).find(|m|m.id==chat.model_id).cloned() else{
   self.notice="Модель отсутствует в каталоге.".into();return;};
  let model_path=self.model_dir.join(&model.filename);if !model_path.exists(){self.notice="Сначала скачайте модель.".into();return;}
  if let Some(db)=&self.db{let _=db.add_message(&id,"user",&prompt);}
  self.messages.push(Message{role:"user".into(),content:prompt.clone()});self.input.clear();
  let(tx,rx)=mpsc::channel();let runtime=app_root().join("runtime");
  std::thread::spawn(move||{let mut engine=LocalEngine::new();
   let answer=engine.start(&runtime,&model_path).and_then(|_|engine.ask(&prompt))
    .unwrap_or_else(|e|format!("Ошибка: {e}"));let _=tx.send(answer);});
  self.pending_reply=Some((rx,id));self.notice="Запрос отправлен локальной модели…".into();
 }
}

impl eframe::App for LocalMindApp {
 fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
  let mut finished=None;
  if let Some((rx,id))=&self.pending_reply{if let Ok(answer)=rx.try_recv(){finished=Some((id.clone(),answer));}}
  if let Some((id,answer))=finished{if let Some(db)=&self.db{let _=db.add_message(&id,"assistant",&answer);}
   self.messages.push(Message{role:"assistant".into(),content:answer});self.pending_reply=None;self.notice.clear();}
  if let Some(rx)=&self.download_rx{while let Ok(ev)=rx.try_recv(){match ev{
   DownloadEvent::Progress(n,t)=>{self.download_done=n;self.download_total=t;self.download_status="Загрузка…".into();}
   DownloadEvent::Finished(p)=>self.download_status=format!("Готово: {}",p.display()),
   DownloadEvent::Failed(e)=>self.download_status=format!("Ошибка: {e}"),}}}

  egui::SidePanel::left("sidebar").exact_width(220.0).show(ctx,|ui|{
   ui.add_space(12.0);ui.heading("LocalMind");ui.add_space(16.0);
   if ui.selectable_label(self.page==Page::Tester,"⌂  Главная").clicked(){self.page=Page::Chats;}
   if ui.selectable_label(self.page==Page::Chats,"💬  Чаты").clicked(){self.page=Page::Chats;}
   if ui.selectable_label(self.page==Page::Catalog,"＋  Каталог моделей").clicked(){self.page=Page::Catalog;}
   if ui.selectable_label(self.page==Page::Settings,"⚙  Настройки").clicked(){self.page=Page::Settings;}
   ui.separator();ui.label("История чатов");
   for c in self.chats.clone(){ui.horizontal(|ui|{
    if ui.selectable_label(self.selected.as_deref()==Some(&c.id),&c.title).clicked(){self.select(c.id.clone());self.page=Page::Chats;}
    if ui.small_button("×").clicked(){if let Some(db)=&self.db{let _=db.delete_chat(&c.id);}
     if self.selected.as_deref()==Some(&c.id){self.selected=None;self.messages.clear();}self.refresh_chats();}
   });}
   ui.with_layout(egui::Layout::bottom_up(egui::Align::Min),|ui|{
    if ui.button("＋ Новый чат").clicked(){self.show_new=true;}ui.label("Локальная работа • без облака");
   });
  });

  egui::CentralPanel::default().show(ctx,|ui|match self.page{
   Page::Chats=>self.chat_page(ui),Page::Tester=>self.tester_page(ui,ctx),
   Page::Catalog=>self.catalog_page(ui),Page::Settings=>self.settings_page(ui,ctx),
  });

  if self.show_new{let mut open=true;egui::Window::new("Новый чат").open(&mut open).collapsible(false).show(ctx,|ui|{
   ui.label("Название");ui.text_edit_singleline(&mut self.new_title);ui.separator();
   ui.label("Установленные модели:");
   let available:Vec<ModelVariant>=self.catalog.iter().flat_map(|f|f.variants.clone())
    .filter(|m|self.model_dir.join(&m.filename).exists()).collect();
   for m in available{if ui.button(format!("{} / {}",m.display_name,m.quantization)).clicked(){
    self.create_chat(m.id);self.page=Page::Chats;self.show_new=false;}}
   if ui.button("Перейти в каталог моделей").clicked(){self.page=Page::Catalog;self.show_new=false;}
  });if !open{self.show_new=false;}}

  if !self.notice.is_empty(){egui::TopBottomPanel::bottom("notice").show(ctx,|ui|{ui.label(&self.notice);});}
  let active_animation=self.page==Page::Tester && self.hardware.is_some();
  let busy=self.pending_reply.is_some() || self.download_rx.is_some();
  if active_animation || busy { ctx.request_repaint_after(std::time::Duration::from_millis(if active_animation {33}else{250})); }
 }
}

impl LocalMindApp {
 fn chat_page(&mut self,ui:&mut egui::Ui){
  if let Some(id)=self.selected.clone(){if let Some(c)=self.chats.iter().find(|c|c.id==id){
   ui.heading(&c.title);ui.label(format!("Модель: {}",c.model_id));ui.separator();}
   egui::ScrollArea::vertical().stick_to_bottom(true).show(ui,|ui|{
    for m in &self.messages{ui.group(|ui|{ui.strong(if m.role=="user"{"Вы"}else{"LocalMind AI"});ui.label(&m.content);});}
   });
   ui.separator();ui.horizontal(|ui|{
    ui.add_sized([ui.available_width()-90.0,60.0],egui::TextEdit::multiline(&mut self.input).hint_text("Введите сообщение…"));
    if ui.add_sized([80.0,60.0],egui::Button::new("Отправить")).clicked(){self.send();}
   });
   ui.small("Поддержка вложений будет добавлена отдельным этапом.");
  }else{ui.vertical_centered(|ui|{ui.add_space(130.0);ui.heading("Добро пожаловать в LocalMind");
   ui.label("Создайте чат и выберите установленную модель.");
   if ui.button("＋ Новый чат").clicked(){self.show_new=true;}
   if ui.button("Каталог моделей").clicked(){self.page=Page::Catalog;}});}
 }
 fn catalog_page(&mut self,ui:&mut egui::Ui){
  ui.heading("Каталог моделей");ui.label("Новые модели добавляются в catalog/models.json.");ui.separator();
  for family in self.catalog.clone(){ui.collapsing(format!("{} — {}",family.publisher,family.family),|ui|{
   ui.label(&family.description);for m in family.variants{ui.group(|ui|{
    ui.strong(&m.display_name);ui.label(format!("{} • {:.2} GB • RAM ≥ {:.0} GB • VRAM ориентир {:.0} GB",
     m.quantization,m.size_gb,m.min_ram_gb,m.min_vram_gb));ui.label(format!("Лицензия: {}",m.license));
    let path=self.model_dir.join(&m.filename);
    if path.exists(){ui.colored_label(egui::Color32::LIGHT_GREEN,"Установлена");
     if ui.button("Удалить модель").clicked(){let _=std::fs::remove_file(path);}}
    else if ui.button("Скачать").clicked(){let(tx,rx)=mpsc::channel();download_model(m.clone(),self.model_dir.clone(),tx);
     self.download_rx=Some(rx);self.download_status="Подготовка…".into();}
    ui.small(&m.official_repository);
   });}
  });}
  ui.separator();ui.label(&self.download_status);
  if let Some(t)=self.download_total{if t>0{ui.add(egui::ProgressBar::new(self.download_done as f32/t as f32).show_percentage());}}
 }
 fn tester_page(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  ui.heading("Тестер компьютера");
  ui.label("Оценка ресурсов и модели, которые могут подойти вашему ПК.");
  ui.add_space(8.0);
  if ui.button("⟳  Проверить компьютер").clicked(){self.hardware=Some(inspect());}
  if let Some(h)=&self.hardware {
   let ram_score=(h.total_ram_gb/32.0).clamp(0.0,1.0);
   let cpu_score=(h.logical_cores as f32/16.0).clamp(0.0,1.0);
   let gpu_score=h.total_vram_gb.map(|v|(v/16.0).clamp(0.0,1.0)).unwrap_or(0.35);
   let score=(ram_score*0.35+cpu_score*0.20+gpu_score*0.45).clamp(0.0,1.0);
   ui.columns(2,|cols|{
    cols[0].group(|ui|{
     ui.heading("Возможности ПК");
     let (rect,_)=ui.allocate_exact_size(egui::vec2(ui.available_width().min(330.0),190.0),egui::Sense::hover());
     let painter=ui.painter_at(rect);
     let center=egui::pos2(rect.center().x,rect.bottom()-18.0);
     let radius=rect.width().min(300.0)*0.43;
     for i in 0..48 { let a=std::f32::consts::PI+(i as f32/48.0)*std::f32::consts::PI;
       let b=std::f32::consts::PI+((i+1) as f32/48.0)*std::f32::consts::PI;
       let t=i as f32/48.0;
       let color=if t<0.45 {egui::Color32::from_rgb(220,75,70)}
         else if t<0.72 {egui::Color32::from_rgb(230,170,65)}
         else {egui::Color32::from_rgb(75,190,125)};
       painter.line_segment([center+egui::vec2(a.cos(),a.sin())*radius,
         center+egui::vec2(b.cos(),b.sin())*radius],egui::Stroke::new(9.0,color));
     }
     let animated_score=ctx.animate_value_with_time(egui::Id::new("pc_gauge_needle"),score,1.1);
     let angle=std::f32::consts::PI+animated_score*std::f32::consts::PI;
     painter.line_segment([center,center+egui::vec2(angle.cos(),angle.sin())*(radius-12.0)],
       egui::Stroke::new(3.0,ui.visuals().text_color()));
     painter.circle_filled(center,7.0,egui::Color32::from_rgb(235,185,75));
     ui.vertical_centered(|ui|{
      ui.heading(format!("{:.0} / 100",score*100.0));
      ui.label(if score<0.4 {"Начальный уровень"} else if score<0.72 {"Средний уровень"} else {"Высокий уровень"});
     });
     ui.separator();
     ui.label(format!("Процессор: {}",h.cpu_name));
     ui.label(format!("Потоки: {}",h.logical_cores));
     ui.label(format!("ОЗУ: {:.1} GB",h.total_ram_gb));
     ui.label(format!("Свободно на дисках: {:.1} GB",h.free_disk_gb));
     ui.label(&h.gpu_note);
    });
    cols[1].group(|ui|{
     ui.heading("Рекомендуемые модели");
     ui.label("Подбор по памяти и объёму файла модели.");
     for m in self.catalog.iter().flat_map(|f|f.variants.iter()) {
      let ram_ok=h.total_ram_gb>=m.min_ram_gb;
      let disk_ok=h.free_disk_gb>=m.size_gb;
      let vram_ok=h.total_vram_gb.map(|v|v>=m.min_vram_gb);
      let (status,color)=if !ram_ok||!disk_ok {("Не хватает ресурсов",egui::Color32::LIGHT_RED)}
       else if vram_ok==Some(false) {("Мало видеопамяти",egui::Color32::LIGHT_RED)}
       else if vram_ok.is_none() {("Проверьте требования к VRAM",egui::Color32::YELLOW)}
       else {("Подходит по базовым требованиям",egui::Color32::LIGHT_GREEN)};
      ui.group(|ui|{
       ui.strong(&m.display_name);
       ui.label(format!("{} • {:.1} GB",m.quantization,m.size_gb));
       ui.colored_label(color,status);
       if self.model_dir.join(&m.filename).exists(){ui.label("Уже установлена");}
       else if ui.button(format!("Скачать##{}",m.id)).clicked(){
        let(tx,rx)=mpsc::channel();download_model(m.clone(),self.model_dir.clone(),tx);
        self.download_rx=Some(rx);self.download_status="Подготовка…".into();
       }
      });
     }
    });
   });
   ui.small("Индекс — приблизительная оценка, а не benchmark. Проверка NVIDIA VRAM использует nvidia-smi; другие GPU пока могут определяться не полностью.");
  } else {
   ui.add_space(24.0);
   ui.label("Нажмите «Проверить компьютер», чтобы увидеть характеристики и рекомендации.");
  }
 }
 fn settings_page(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  ui.heading("Настройки");let old=self.dark;ui.checkbox(&mut self.dark,"Тёмная тема");
  if old!=self.dark{self.apply_theme(ctx);}
  ui.horizontal(|ui|{ui.label("Язык:");
   egui::ComboBox::from_id_salt("language").selected_text(&self.language).show_ui(ui,|ui|{
    ui.selectable_value(&mut self.language,"Русский".into(),"Русский");
    ui.selectable_value(&mut self.language,"English".into(),"English");});});
  ui.separator();ui.label(format!("Папка моделей: {}",self.model_dir.display()));
  ui.label("Выбор другой папки и полноценная локализация будут добавлены в следующих версиях.");
  ui.label("История чатов хранится в SQLite в локальной папке приложения.");
 }
}
