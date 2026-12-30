use crate::{catalog::{load_catalog,ModelFamily,ModelVariant},
 database::{Chat,Database,Message},hardware::{inspect,HardwareReport},chat::{spawn_engine_worker,EngineCommand},
 models::{download_model,DownloadEvent}};
use eframe::egui;
use std::{path::PathBuf,sync::mpsc::{self,Receiver,Sender}};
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
 show_new:bool, hardware:Option<HardwareReport>, hardware_rx:Option<Receiver<HardwareReport>>, dark:bool, language:String,
 model_dir:PathBuf, download_rx:Option<Receiver<DownloadEvent>>, download_status:String,
 download_done:u64, download_total:Option<u64>, notice:String,
 pending_reply:Option<(Receiver<String>,String)>, engine_tx:Sender<EngineCommand>,
}

impl LocalMindApp {
 pub fn new(cc:&eframe::CreationContext<'_>)->Self {
  let data=dirs::data_local_dir().unwrap_or_else(||PathBuf::from(".")).join("LocalMind");
  let _=std::fs::create_dir_all(&data);
  let db=Database::open(&data.join("localmind.sqlite")).ok();
  let chats=db.as_ref().and_then(|d|d.chats().ok()).unwrap_or_default();
  let catalog=load_catalog(&app_root().join("catalog").join("models.json")).unwrap_or_default();
  let model_dir=data.join("models"); let _=std::fs::create_dir_all(&model_dir);
  let engine_tx=spawn_engine_worker();

  // Open on the PC tester and scan hardware in the background so the user
  // immediately sees the compatibility results without blocking the UI.
  let (hardware_tx, hardware_rx)=mpsc::channel();
  std::thread::spawn(move||{let _=hardware_tx.send(inspect());});

  let app=Self{page:Page::Tester,db,chats,selected:None,messages:vec![],catalog,input:String::new(),
   new_title:"Новый чат".into(),show_new:false,hardware:None,hardware_rx:Some(hardware_rx),dark:true,language:"Русский".into(),
   model_dir,download_rx:None,download_status:"Нет активных загрузок".into(),download_done:0,
   download_total:None,notice:String::new(),pending_reply:None,engine_tx};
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
  if self.pending_reply.is_some(){return;}
  let prompt=self.input.trim().to_string();if prompt.is_empty(){return;}
  let Some(id)=self.selected.clone() else{return;};
  let Some(chat)=self.chats.iter().find(|c|c.id==id).cloned() else{return;};
  let Some(model)=self.catalog.iter().flat_map(|f|f.variants.iter()).find(|m|m.id==chat.model_id).cloned() else{
   self.notice="Модель отсутствует в каталоге.".into();return;};
  let model_path=self.model_dir.join(&model.filename);if !model_path.exists(){self.notice="Сначала скачайте модель.".into();return;}
  if let Some(db)=&self.db{let _=db.add_message(&id,"user",&prompt);}
  self.messages.push(Message{role:"user".into(),content:prompt.clone()});self.input.clear();
  let(tx,rx)=mpsc::channel();let runtime=app_root().join("runtime");
  if self.engine_tx.send(EngineCommand::Ask{runtime,model:model_path,prompt,reply:tx}).is_err(){
   self.notice="Фоновый движок завершился. Перезапустите LocalMind.".into();return;
  }
  self.pending_reply=Some((rx,id));self.notice="Запрос отправлен локальной модели…".into();
 }
}

impl eframe::App for LocalMindApp {
 fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
  let mut finished=None;
  let mut reply_disconnected=false;
  if let Some((rx,id))=&self.pending_reply{
   match rx.try_recv(){
    Ok(answer)=>finished=Some((id.clone(),answer)),
    Err(std::sync::mpsc::TryRecvError::Disconnected)=>reply_disconnected=true,
    Err(std::sync::mpsc::TryRecvError::Empty)=>{},
   }
  }
  if let Some((id,answer))=finished{if let Some(db)=&self.db{let _=db.add_message(&id,"assistant",&answer);}
   if self.selected.as_deref()==Some(&id){self.messages.push(Message{role:"assistant".into(),content:answer});}
   self.pending_reply=None;self.notice.clear();}
  else if reply_disconnected {self.pending_reply=None;self.notice="Локальный движок завершился без ответа.".into();}

  let mut hardware_finished=None;
  let mut hardware_disconnected=false;
  if let Some(rx)=&self.hardware_rx {
   match rx.try_recv(){
    Ok(report)=>hardware_finished=Some(report),
    Err(std::sync::mpsc::TryRecvError::Disconnected)=>hardware_disconnected=true,
    Err(std::sync::mpsc::TryRecvError::Empty)=>{},
   }
  }
  if let Some(report)=hardware_finished {self.hardware=Some(report);self.hardware_rx=None;}
  else if hardware_disconnected {self.hardware_rx=None;self.notice="Не удалось проверить оборудование.".into();}
  let mut clear_download=false;
  if let Some(rx)=&self.download_rx {
   loop { match rx.try_recv() {
    Ok(DownloadEvent::Progress(n,t))=>{self.download_done=n;self.download_total=t;self.download_status="Загрузка…".into();}
    Ok(DownloadEvent::Finished(p))=>{self.download_status=format!("Готово: {}",p.display());clear_download=true;break;}
    Ok(DownloadEvent::Failed(e))=>{self.download_status=format!("Ошибка: {e}");clear_download=true;break;}
    Err(std::sync::mpsc::TryRecvError::Empty)=>break,
    Err(std::sync::mpsc::TryRecvError::Disconnected)=>{self.download_status="Загрузка прервана.".into();clear_download=true;break;}
   }}
  }
  if clear_download { self.download_rx=None; }

  egui::SidePanel::left("sidebar").exact_width(220.0).show(ctx,|ui|{
   ui.add_space(12.0);ui.heading("LocalMind");ui.add_space(16.0);
   if ui.selectable_label(self.page==Page::Chats,"💬  Чаты").clicked(){self.page=Page::Chats;}
   if ui.selectable_label(self.page==Page::Tester,"⚙  Тестер ПК").clicked(){self.page=Page::Tester;}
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
   Page::Chats=>self.chat_page(ui),Page::Tester=>self.tester_page(ui),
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
  // Idle UI does not need polling; wake only while a download, reply, or hardware scan is active.
  if self.pending_reply.is_some() || self.download_rx.is_some() || self.hardware_rx.is_some() {
   ctx.request_repaint_after(std::time::Duration::from_millis(if self.pending_reply.is_some(){100}else{200}));
  }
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
 fn tester_page(&mut self,ui:&mut egui::Ui){
  ui.heading("Тестер ПК");ui.label("Характеристики компьютера и предварительная совместимость с моделями.");
  if ui.add_enabled(self.hardware_rx.is_none(),egui::Button::new("Померить ПК")).clicked(){
   let(tx,rx)=mpsc::channel();
   std::thread::spawn(move||{let _=tx.send(inspect());});
   self.hardware_rx=Some(rx);
  }
  if self.hardware_rx.is_some(){ui.label("Проверка оборудования…");}
  if let Some(h)=&self.hardware{ui.group(|ui|{
   ui.label(format!("Процессор: {}",h.cpu_name));ui.label(format!("Логических потоков: {}",h.logical_cores));
   ui.label(format!("ОЗУ: {:.1} GB (доступно {:.1} GB)",h.total_ram_gb,h.available_ram_gb));
   ui.label(format!("Свободно на дисках: {:.1} GB",h.free_disk_gb));
   ui.label(&h.gpu_note);
  });ui.separator();ui.heading("Предварительная совместимость");
   for m in self.catalog.iter().flat_map(|f|f.variants.iter()){
    let ram_ok=h.total_ram_gb>=m.min_ram_gb;
    let disk_ok=h.free_disk_gb>=m.size_gb*1.1;
    let available_vram=h.free_vram_gb.or(h.total_vram_gb);
    let vram_low=available_vram.map(|v|v<m.min_vram_gb).unwrap_or(false);
    let status=if !ram_ok||!disk_ok {"не хватает ОЗУ или места"}
     else if h.total_vram_gb.is_none() {"CPU-режим; скорость зависит от процессора"}
     else if vram_low {"частичная выгрузка на CPU; будет медленнее"}
     else {"подходит по базовым требованиям"};
    ui.label(format!("{} — {}",m.display_name,status));
   }}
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
