use anyhow::{Context,Result};
use serde_json::json;
use std::{path::Path,process::{Child,Command,Stdio},thread,time::Duration};

pub struct LocalEngine { child:Option<Child>, base:String }
impl LocalEngine {
    pub fn new()->Self {Self{child:None,base:"http://127.0.0.1:9931".into()}}
    pub fn start(&mut self,runtime:&Path,model:&Path)->Result<()> {
        self.stop();
        let exe=runtime.join("llama-server.exe");
        if !exe.exists(){anyhow::bail!("Не найден runtime/llama-server.exe");}
        self.child=Some(Command::new(exe).arg("-m").arg(model)
            .arg("--host").arg("127.0.0.1").arg("--port").arg("9931")
            .arg("-c").arg("4096").arg("-ngl").arg("99")
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn().context("Не удалось запустить llama-server")?);
        for _ in 0..60 {
            if reqwest::blocking::get(format!("{}/health",self.base)).is_ok(){return Ok(());}
            thread::sleep(Duration::from_millis(500));
        }
        anyhow::bail!("Локальный сервер не ответил за 30 секунд")
    }
    pub fn ask(&self,prompt:&str)->Result<String>{
        let body=json!({"model":"local","messages":[{"role":"user","content":prompt}],
            "temperature":0.7,"stream":false});
        let v:serde_json::Value=reqwest::blocking::Client::new()
            .post(format!("{}/v1/chat/completions",self.base)).json(&body)
            .send()?.error_for_status()?.json()?;
        Ok(v["choices"][0]["message"]["content"].as_str()
            .unwrap_or("Пустой ответ модели").to_string())
    }
    pub fn stop(&mut self){if let Some(mut c)=self.child.take(){let _=c.kill();let _=c.wait();}}
}
impl Drop for LocalEngine {fn drop(&mut self){self.stop();}}
