<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { open } from '@tauri-apps/plugin-dialog';
  import { Wrench, Star, Copy, X } from '@lucide/svelte';
  import { bytes, type Entry, type Listing, type Device } from './lib/types';
  export let local:Listing, remote:Listing, device:Device|null, peer:string;
  export let navigate:(path:string)=>void, send:(files:Entry[],destination:string)=>void;
  export let notify:(msg:string)=>void;
  type Pair={source:string,target:string};
  type Profile={stars:string[],pair?:Pair};
  let profiles:Record<string,Profile>={};
  try { profiles=JSON.parse(localStorage.getItem('sf-profiles')||'{}')||{}; } catch {}
  let popup:HTMLElement, text='', note='', comparing=false, current:Pair|null=null;
  let missing:Entry[]=[], conflicts:string[]=[], equal:string[]=[], observed='', session:Device|null=null;
  let downloader=localStorage.getItem('sf-downloads')||'';
  $: profile=profiles[peer]||{stars:[]};
  $: if (session!==device || observed!==peer) {
    session=device; observed=peer; current=null; text=''; note=''; missing=[]; conflicts=[]; equal=[];
    if(device && peer && profiles[peer]?.pair) void compare(profiles[peer].pair!,true);
  }
  function save(value:Profile){
    profiles={...profiles,[peer]:value};
    localStorage.setItem('sf-profiles',JSON.stringify(profiles));
  }
  let folders:string[]=[];
  async function recent(){
    try{
      folders=await invoke<string[]>('downloader_folders');
      note=folders.length?'':'Nenhum download disponível no histórico.';
    }catch(e){note=String(e)}
  }
  async function choose(){
    const selected=await open({directory:true,title:'Pasta de músicas do SFDownloader'});
    if(typeof selected==='string'){downloader=selected;localStorage.setItem('sf-downloads',selected)}
  }
  async function compare(pair:Pair,auto=false){
    if(!pair.source || !pair.target || !device || comparing)return;
    const connected=device;
    comparing=true; current=null; missing=[]; conflicts=[]; equal=[]; note='Comparando arquivos…';
    try{
      const [a,b]=await Promise.all([invoke<Listing>('local_list',{path:pair.source}),invoke<Listing>('remote_list',{path:pair.target})]);
      const dest=new Map(b.entries.map(e=>[e.name.toLowerCase(),e]));
      const fresh:Entry[]=[], different:string[]=[], matches:string[]=[];
      for(const f of a.entries){
        if(device!==connected)return;
        if(f.isDir || /\.(part|crdownload|tmp|download)$/i.test(f.name))continue;
        const other=dest.get(f.name.toLowerCase());
        if(!other){fresh.push(f);continue}
        if(!auto && device.chunks && !other.isDir && f.size===other.size && await invoke<boolean>('same_file',{local:f.path,path:other.path}))matches.push(f.name);
        else different.push(f.name);
      }
      if(device!==connected)return;
      current=pair; missing=fresh; conflicts=different; equal=matches;
      note=auto?'Verificação automática por nome.':'Comparação concluída.';
      if(auto && fresh.length)notify(fresh.length+' novos arquivos. Revise em Ferramentas.');
    }catch(e){note=String(e);if(auto)notify('Não foi possível comparar as pastas salvas.')}
    finally{comparing=false}
  }
  async function exchange(receive:boolean){
    const connected=device;
    try{
      const result=await invoke<string>('exchange_text',{text:receive?null:text});
      if(connected!==device)return;
      if(receive && result)text=result;
      note=receive?(result?'Texto recebido.':'Nenhum texto disponível.'):'Enviado. Abra Atividade no celular.';
    }catch(e){note=String(e)}
  }
</script>
<button class="tools-trigger" title="Ferramentas" aria-label="Ferramentas" popovertarget="tools"><Wrench size={16}/>{#if missing.length}<b>{missing.length}</b>{/if}</button>
<section id="tools" popover="auto" bind:this={popup} aria-label="Ferramentas">
  <header><h2>Ferramentas</h2><button aria-label="Fechar ferramentas" popovertarget="tools" popovertargetaction="hide"><X size={16}/></button></header>
  {#if note}<p role="status">{note}</p>{/if}
  <h3>Pastas do celular</h3>
  {#if peer}
    <button disabled={!remote.path} on:click={()=>save({...profile,stars:profile.stars.includes(remote.path)?profile.stars.filter(p=>p!==remote.path):[...profile.stars,remote.path]})}><Star size={15}/>{profile.stars.includes(remote.path)?'Remover favorita':'Favoritar pasta atual'}</button>
    {#each profile.stars as path}<button on:click={()=>{popup.hidePopover();navigate(path)}}>{path}</button>{/each}
  {:else}<p>Conecte um celular lembrado para salvar favoritos e sincronizações.</p>{/if}
  <h3>Sincronização · PC → celular</h3>
  <p>Somente arquivos da pasta, sem subpastas. Nomes existentes são preservados. A verificação automática pede confirmação antes do envio.</p>
  <button on:click={recent}>Pastas recentes do SFDownloader</button>
  <button on:click={choose}>Escolher pasta</button>
  {#each folders as folder}
    <button on:click={()=>{downloader=folder;localStorage.setItem('sf-downloads',folder);folders=[]}}>{folder}</button>
  {/each}
  {#if downloader}<p>{downloader}</p><button disabled={!remote.path||comparing} on:click={()=>compare({source:downloader,target:remote.path})}>Comparar SFDownloader com {remote.path}</button>{/if}
  <button disabled={!device||!local.path||!remote.path||comparing} on:click={()=>compare({source:local.path,target:remote.path})}>Comparar pastas abertas</button>
  {#if profile.pair}<p>Ao conectar · {profile.pair.source} → {profile.pair.target}</p><button on:click={()=>save({stars:profile.stars})}>Desativar verificação automática</button>{/if}
  {#if current}
    <p>{current.source} → {current.target}</p>
    {#if peer}<button on:click={()=>save({...profile,pair:current!})}>Verificar este par ao conectar</button>{/if}
    <details><summary>{missing.length} novos · {bytes(missing.reduce((s,f)=>s+f.size,0))}</summary>{#each missing as f}<p>{f.name}</p>{/each}</details>
    <details><summary>{equal.length} idênticos (SHA-256) · {conflicts.length} mesmo nome, sem igualdade confirmada</summary>{#each equal as name}<p>Idêntico · {name}</p>{/each}{#each conflicts as name}<p>Preservado · {name}</p>{/each}</details>
    <button class="send" disabled={!missing.length} on:click={()=>{if(current)send(missing,current.target);missing=[];current=null;popup.hidePopover()}}>Enviar novos arquivos</button>
  {/if}
  <h3>Área de transferência</h3>
  <textarea aria-label="Texto compartilhado" placeholder="Cole ou receba texto do celular" maxlength="16000" bind:value={text}></textarea>
  <button disabled={!device?.chunks||!text} on:click={()=>exchange(false)}>Enviar</button>
  <button disabled={!device?.chunks} on:click={()=>exchange(true)}>Receber</button>
  <button disabled={!text} on:click={()=>navigator.clipboard.writeText(text).then(()=>note='Copiado.',()=>note='Selecione o texto e use Ctrl+C.')}><Copy size={14}/>Copiar</button>

</section>
<style>
  #tools{position:fixed;inset:50px 12px auto auto;margin:0;width:min(440px,94vw);max-height:calc(100vh - 62px);overflow:auto;background:var(--panel);color:var(--text);padding:20px;border:none;border-radius:16px;box-shadow:0 14px 54px #0005;font-size:13px;overflow-wrap:anywhere}
  header{display:flex;align-items:center;justify-content:space-between}h2{font-size:17px}h3{margin:18px 0 7px;font-size:14px}p,details{color:var(--muted);line-height:1.55;margin:7px 0}summary{cursor:pointer}
  button,textarea{padding:9px;border:0;color:var(--text);background:var(--raised);border-radius:8px;font:inherit}
  button{display:inline-flex;align-items:center;gap:6px;margin:2px;max-width:100%;overflow-wrap:anywhere}
  .tools-trigger{background:transparent;color:var(--muted);align-self:center}
  button:hover,.send,b{color:var(--accent);background:var(--accent-dark)}
  textarea{display:block;width:100%;resize:vertical;margin-bottom:6px}
</style>
