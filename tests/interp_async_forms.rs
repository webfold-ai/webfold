//! Generators, the order of async work, form-control state and `%TypedArray%.from` in page scripts. Each expectation is what
//! Chromium 1243 answers for the same expression (the `exprs-gen-async`, `exprs-forms` and `exprs-typedarray-from` sets of
//! `tests/harness/js-expr-parity` in webfold-bench hold the full lists).

mod common;
use common::*;
use serde_json::{json, Value};

async fn page() -> Cdp {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(webfold::cdp::serve_listener(
        webfold::engine::Engine::new(),
        listener,
    ));
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    c
}

async fn eval(c: &mut Cdp, expr: &str) -> Value {
    let r = c
        .page(
            "Runtime.evaluate",
            json!({"expression": expr, "returnByValue": true, "awaitPromise": true}),
        )
        .await
        .unwrap_or_else(|e| panic!("{expr}: {e}"));
    assert!(r.get("exceptionDetails").is_none(), "{expr}: {r}");
    r["result"]["value"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_generator_body_runs_only_as_far_as_it_is_asked() {
    let mut c = page().await;
    let src = "(()=>{const l=[];function* g(){l.push('start');yield 1;l.push('mid');yield 2;l.push('end')};const it=g();l.push('made');it.next();l.push('after1');it.next();l.push('after2');it.next();return l.join()})()";
    assert_eq!(
        eval(&mut c, src).await,
        json!("made,start,after1,mid,after2,end")
    );
    let src = "(()=>{function* g(){const a=yield;const b=yield;return [a,b]};const it=g();it.next();it.next('x');return JSON.stringify(it.next('y'))})()";
    assert_eq!(
        eval(&mut c, src).await,
        json!("{\"value\":[\"x\",\"y\"],\"done\":true}")
    );
    let src = "(()=>{function* nat(){let i=0;for(;;)yield i++};const r=[];for(const v of nat()){if(v>4)break;r.push(v)}return r.join()})()";
    assert_eq!(eval(&mut c, src).await, json!("0,1,2,3,4"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn async_functions_continue_in_the_microtask_order_chrome_uses() {
    let mut c = page().await;
    let src = "(async()=>{const l=[];async function a1(){l.push('a1 start');await a2();l.push('a1 end')};async function a2(){l.push('a2')};l.push('script start');setTimeout(()=>l.push('setTimeout'),0);a1();new Promise(r=>{l.push('p1');r()}).then(()=>l.push('p2'));l.push('script end');await new Promise(r=>setTimeout(r,5));return l.join()})()";
    assert_eq!(
        eval(&mut c, src).await,
        json!("script start,a1 start,a2,p1,script end,a1 end,p2,setTimeout")
    );
    let src = "(async()=>{const l=[];Promise.resolve().finally(()=>l.push('fin')).then(()=>l.push('after'));Promise.resolve().then(()=>l.push('p1')).then(()=>l.push('p2')).then(()=>l.push('p3'));await new Promise(r=>setTimeout(r,5));return l.join()})()";
    assert_eq!(eval(&mut c, src).await, json!("fin,p1,p2,p3,after"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_control_keeps_its_live_state_apart_from_its_attributes() {
    let mut c = page().await;
    let t = |body: &str| format!("(()=>{{const d=document.createElement('div');{body}}})()");
    let src = t("d.innerHTML='<input value=abc>';const i=d.firstChild;i.value='x';i.setAttribute('value','new');return [i.value,i.getAttribute('value'),i.defaultValue].join()");
    assert_eq!(eval(&mut c, &src).await, json!("x,new,new"));
    let src = t("d.innerHTML='<input type=checkbox checked>';const i=d.firstChild;i.checked=false;return [i.checked,i.hasAttribute('checked'),i.defaultChecked,d.innerHTML].join()");
    assert_eq!(
        eval(&mut c, &src).await,
        json!("false,true,true,<input type=\"checkbox\" checked=\"\">")
    );
    let src = t("d.innerHTML='<form><input value=abc></form>';const f=d.firstChild;const i=f.firstChild;i.value='x';f.reset();return i.value");
    assert_eq!(eval(&mut c, &src).await, json!("abc"));
    let src = t("d.innerHTML='<input type=radio name=r><input type=radio name=r>';const [a,b]=d.children;a.checked=true;b.checked=true;return [a.checked,b.checked].join()");
    assert_eq!(eval(&mut c, &src).await, json!("false,true"));
    let src = t("d.innerHTML='<select><option value=a>A<option value=b>B</select>';const s=d.firstChild;s.selectedIndex=-1;const r=[s.value,s.selectedIndex];s.selectedIndex=1;r.push(s.value);return r.join()");
    assert_eq!(eval(&mut c, &src).await, json!(",-1,b"));
    assert_eq!(
        eval(&mut c, "JSON.stringify('a\\nb')").await,
        json!("\"a\\nb\"")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_array_from_takes_generators_a_this_arg_and_the_receiver_type() {
    let mut c = page().await;
    assert_eq!(
        eval(
            &mut c,
            "Uint8Array.from((function*(){yield* [1,2,3]})()).join()"
        )
        .await,
        json!("1,2,3")
    );
    assert_eq!(
        eval(
            &mut c,
            "Uint8Array.from([1,2,3],function(x,i){return this.o+i},{o:10}).join()"
        )
        .await,
        json!("10,11,12")
    );
    assert_eq!(
        eval(&mut c, "Uint16Array.from.call(Uint8Array,[300]).join()").await,
        json!("44")
    );
    assert_eq!(
        eval(
            &mut c,
            "(()=>{try{Uint8Array.from([1],5)}catch(e){return e.name}})()"
        )
        .await,
        json!("TypeError")
    );
    assert_eq!(
        eval(&mut c, "Float64Array.from([3,1,2]).toSorted().join()").await,
        json!("1,2,3")
    );
}
