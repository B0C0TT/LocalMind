use anyhow::{Context,Result};
use serde_json::json;
use std::{fs::{OpenOptions,read_to_string},path::Path,process::{Child,Command,Stdio},thread,time::Duration};

pub struct LocalEngine { child:Option<Child>, base:String }
impl LocalEngine {
    pub fn new()->Self {Self{child:None,base:"http://127.0.0.1:9931".into()}}
    pub fn start(&mut self,runtime:&Path,model:&Path)->Result<()> {
        self.stop();
        let exe=runtime.join("llama-server.exe");
        if !exe.exists(){anyhow::bail!("Не найден runtime/llama-server.exe");}

        // Keep llama.cpp output so startup and model-loading errors can be diagnosed.
        let log_path=runtime.join("llama-server.log");
        let log=OpenOptions::new().create(true).truncate(true).write(true).open(&log_path)
            .with_context(|| format!("Не удалось создать лог {}",log_path.display()))?;
        let stdout=log.try_clone().context("Не удалось открыть лог для stdout")?;

        self.child=Some(Command::new(exe).arg("-m").arg(model)
            .arg("--host").arg("127.0.0.1").arg("--port").arg("9931")
            .arg("-c").arg("2048").arg("-np").arg("1").arg("-ngl").arg("12")
            .stdin(Stdio::null()).stdout(Stdio::from(stdout)).stderr(Stdio::from(log))
            .spawn().context("Не удалось запустить llama-server")?);

        // /health may return HTTP 503 while the model is still loading.
        // Do not treat any HTTP response as readiness: require a successful status.
        for _ in 0..120 {
            if let Some(child)=self.child.as_mut() {
                if let Some(status)=child.try_wait().context("Не удалось проверить llama-server")? {
                    let log_text=read_to_string(&log_path).unwrap_or_default();
                    anyhow::bail!("llama-server завершился при запуске ({status}). Лог: {}\n{}",
                        log_path.display(),log_text);
                }
            }
            if let Ok(response)=reqwest::blocking::get(format!("{}/health",self.base)) {
                if response.status().is_success(){return Ok(());}
            }
            thread::sleep(Duration::from_secs(1));
        }
        let log_text=read_to_string(&log_path).unwrap_or_default();
        anyhow::bail!("llama-server не стал готов за 120 секунд. Лог: {}\n{}",
            log_path.display(),log_text)
    }
    pub fn ask(&self,prompt:&str)->Result<String>{
        let body=json!({"model":"local","messages":[{"role":"user","content":prompt}],
            "temperature":0.7,"stream":false});
        let response=reqwest::blocking::Client::new()
            .post(format!("{}/v1/chat/completions",self.base)).json(&body)
            .send().context("Не удалось отправить запрос в llama-server")?;
        if !response.status().is_success() {
            let status=response.status();
            let details=response.text().unwrap_or_default();
            anyhow::bail!("llama-server вернул HTTP {status}: {details}");
        }
        let v:serde_json::Value=response.json().context("llama-server вернул некорректный JSON")?;
        Ok(v["choices"][0]["message"]["content"].as_str()
            .unwrap_or("Пустой ответ модели").to_string())
    }
    pub fn stop(&mut self){if let Some(mut c)=self.child.take(){let _=c.kill();let _=c.wait();}}
}
impl Drop for LocalEngine {fn drop(&mut self){self.stop();}}
