extern crate apeiron;
mod dom;mod css_selector;
use dom::Document;
use css_selector::{select_all,select_first};
use std::{hint::black_box,time::Instant};
fn fixture(n:usize)->Document{
 let mut d=Document::new("https://example.test/");
 let root=d.create_element("html"); d.document_element=Some(root);
 let body=d.create_element("body");d.append_child(root,body);
 let heading=d.create_element("h1");d.append_child(body,heading);let t=d.create_text_node("Quarterly figures");d.append_text_child(heading,t);
 let table=d.create_element("table");d.append_child(body,table);
 let tbody=d.create_element("tbody");d.append_child(table,tbody);
 let ul=d.create_element("ul");d.append_child(body,ul);
 for i in 0..n{
  let tr=d.create_element("tr");d.append_child(tbody,tr);
  for j in 0..2 {let td=d.create_element("td");d.append_child(tr,td);let t=d.create_text_node(&format!("item-{i:04}-{j}"));d.append_text_child(td,t);}
  let li=d.create_element("li");d.set_attribute(li,"class",Some("row"));d.append_child(ul,li);
  let t=d.create_text_node("row");d.append_text_child(li,t);
  if i%3==0 {let t=d.create_text_node("\n");d.append_text_child(ul,t);}
 }
 d
}
fn main(){
 let d=fixture(2000);
 assert_eq!(select_all(&d,"tr td:first-child").len(),2000);
 assert_eq!(select_all(&d,"li.row:nth-child(even)").len(),1000);
 assert_eq!(select_all(&d,"li.row:nth-last-child(even)").len(),1000);
 assert_eq!(select_all(&d,"li.row:nth-of-type(even)").len(),1000);
 assert_eq!(select_all(&d,"li.row:nth-child(even of .row)").len(),1000);
 assert_eq!(select_first(&d,"h1"),select_all(&d,"h1").first().copied());
 for selector in ["tr td:first-child","li.row:nth-child(even)","li.row:nth-last-child(even)","li.row:nth-of-type(even)","li.row:nth-child(even of .row)","h1"]{
  let mut ts=Vec::new();let mut ids=Vec::new();
  for _ in 0..13{
   let t=Instant::now();
   ids=if selector=="h1" {select_first(black_box(&d),black_box(selector)).into_iter().collect()}else{select_all(black_box(&d),black_box(selector))};
   black_box(&ids);ts.push(t.elapsed().as_secs_f64()*1000.);
  }ts.sort_by(f64::total_cmp);
  let hash=ids.iter().fold(0_u64,|h,&i|h.wrapping_mul(1099511628211).wrapping_add(i as u64));
  println!("{selector}: median_ms={:.5} count={} ordered_signature={hash}",ts[6],ids.len());
 }
}
