use crate::catalog::ModelVariant;
use std::{fs::File,io::{Read,Write},path::PathBuf,sync::mpsc::Sender};

#[derive(Clone,Debug)]
pub enum DownloadEvent { Progress(u64,Option<u64>), Finished(PathBuf), Failed(String) }

pub fn download_model(model:ModelVariant,folder:PathBuf,tx:Sender<DownloadEvent>) {
    std::thread::spawn(move || {
        let result=(||->anyhow::Result<PathBuf>{
            std::fs::create_dir_all(&folder)?;
            let target=folder.join(&model.filename);
            let partial=folder.join(format!("{}.part",model.filename));
            let existing=partial.metadata().map(|m|m.len()).unwrap_or(0);
            let client=reqwest::blocking::Client::builder().user_agent("LocalMind/0.1").build()?;
            let mut req=client.get(&model.url);
            if existing>0 { req=req.header(reqwest::header::RANGE,format!("bytes={}-",existing)); }
            let mut response=req.send()?;
            if !response.status().is_success(){anyhow::bail!("HTTP {}",response.status());}
            let append=existing>0 && response.status()==reqwest::StatusCode::PARTIAL_CONTENT;
            let mut file=if append {std::fs::OpenOptions::new().append(true).open(&partial)?}
                else {File::create(&partial)?};
            let mut done=if append {existing}else{0};
            let total=response.content_length().map(|n|n+done);
            let mut buf=[0u8;1024*1024];
            loop {
                let n=response.read(&mut buf)?; if n==0{break;}
                file.write_all(&buf[..n])?; done+=n as u64;
                let _=tx.send(DownloadEvent::Progress(done,total));
            }
            file.sync_all()?; std::fs::rename(&partial,&target)?; Ok(target)
        })();
        match result {Ok(p)=>{let _=tx.send(DownloadEvent::Finished(p));},
            Err(e)=>{let _=tx.send(DownloadEvent::Failed(e.to_string()));}}
    });
}
