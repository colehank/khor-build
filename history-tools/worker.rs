use khor_core::{ObservationNamespace, SessionId};
use khor_gui_core::chat::{history_page_view,history_record,history_projection,history_seek};
use khor_node::{Node,session_content::{ContentReference,ReadBinding}};
use serde_json::{Value,json};
use std::{fs,io::{self,BufRead},path::{Path,PathBuf}};

async fn dispatch(root:&Path, node:&Node, binding:&ReadBinding, operation:&str, b:&Value)->Result<Value,String> {
    let id=&binding.view().0;
    let encoded=binding.encode()?;
    let key=b["requestKey"].as_str().unwrap_or("");
    let cursor=b["cursor"].as_str().filter(|s| *s!="snapshot-tail");
    let answer=match operation {
      "history_begin"=>json!(node.content_begin(binding).await?),
      "history_cancel"=>{node.content_cancel(binding,key).await?;Value::Null},
      "history_page"=>json!(history_page_view(root,id,&encoded,cursor,b["newer"].as_bool().unwrap_or(false),key,b["toolSummaries"].as_bool().unwrap_or(false)).await?),
      "history_activity"=>json!(khor_gui_core::chat::history_activity(root,id,&encoded,cursor.ok_or("cursor")?,serde_json::from_value(b["query"].clone()).map_err(|e|e.to_string())?,key).await?),
      "history_turns"=>json!(khor_gui_core::chat::history_turns(root,id,&encoded,cursor,b["before"].as_str(),key).await?),
      "history_seek"=>json!(history_seek(root,id,&encoded,cursor.ok_or("cursor")?,b["fraction"].as_f64().ok_or("fraction")?,key).await?),
      "history_record"=>json!(history_record(root,id,&encoded,cursor.ok_or("cursor")?,b["from"].as_u64().ok_or("from")?,key).await?),
      "history_projection"=>json!(history_projection(root,id,&encoded,key,cursor.ok_or("cursor")?,b["start"].as_u64().ok_or("start")?,
            b["end"].as_u64().ok_or("end")?,b["scaffold"].as_str().map(String::from)).await?),
      _=>return Err("unsupported history operation".into()),
    }; Ok(answer)
}
#[tokio::main]
async fn main() {
    let args:Vec<_>=std::env::args_os().skip(1).collect();assert_eq!(args.len(),3);
    let root=PathBuf::from(&args[0]);fs::create_dir_all(&root).unwrap();
    let node=Node::open_as(root.clone(),"readonly-snapshot").unwrap();
    let namespace=match std::env::var("HISTORY_PROVIDER").as_deref(){Ok("codex"|"claude")=>ObservationNamespace::Native,_=>ObservationNamespace::Acp};
    let native=std::env::var("HISTORY_NATIVE_ID").unwrap_or_else(|_|"readonly-snapshot".into());
    let agent=std::env::var("HISTORY_PROVIDER").unwrap_or_else(|_|"codex".into());let id=args[2].to_str().unwrap();
    assert!(native.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'||c==b'_'));assert!(matches!(agent.as_str(),"codex"|"claude"));
    let binding=ReadBinding::new(SessionId(id.into()),ContentReference{home:node.device(),namespace,agent:agent.clone(),native_id:native.clone()}).unwrap();
    let path=if namespace==ObservationNamespace::Native {
      if agent=="claude"{root.join(".claude/projects/snapshot").join(format!("{native}.jsonl"))}
      else{root.join(".codex/sessions/2026/12/02").join(format!("rollout-2026-12-02T00-00-00-{native}.jsonl"))}
    }else{
      let key=serde_json::to_vec(&(1,node.device(),&agent,&native)).unwrap();
      let current=root.join(".khor/acp-journal").join(blake3::hash(&key).to_hex().as_str()).join("current");fs::create_dir_all(&current).unwrap();
      if !current.join("manifest.json").exists(){fs::write(current.join("manifest.json"),json!({"version":1,"identity":{"home":node.device(),"agent":agent,"native_id":native},"opening":"new","gaps":0,"active_turn":null}).to_string()).unwrap();}
      current.join("records.jsonl")
    };
    if !path.exists(){fs::create_dir_all(path.parent().unwrap()).unwrap();fs::copy(&args[1],&path).unwrap();}
    for line in io::stdin().lock().lines().map_while(Result::ok) {
       let r:Value=serde_json::from_str(&line).unwrap();let op=r["op"].as_str().unwrap_or("");
       let result=dispatch(&root,&node,&binding,op,&r["body"]).await;
       println!("{}",match result{Ok(value)=>json!({"seq":r["seq"],"ok":value}),Err(error)=>json!({"seq":r["seq"],"error":error})});
    }
}
