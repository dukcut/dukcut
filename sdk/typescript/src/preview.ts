import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Dukcut, RenderOptions } from "./index.js";
import type { Project } from "./types.js";

export type PreviewOptions = Pick<RenderOptions, "scale" | "workers" | "signal" | "onProgress" | "crf" | "preset">;

/** Render a portable local review file. Keep source paths, URLs and unneeded
 * project metadata out of the file. The embedded movie includes its audio. */
export async function preview(cli: Dukcut, project: string, html: string, options: PreviewOptions = {}) {
  if (!/\.html?$/i.test(html)) throw new Error("Expected a preview .html file");
  const source: Project = JSON.parse(await readFile(project, "utf8"));
  const dir = await mkdtemp(join(tmpdir(), "dukcut-preview-"));
  try {
    const file = join(dir, "preview.mp4");
    const { frames } = await cli.render(project, file, { ...options, scale: options.scale ?? 0.5 });
    const video = await readFile(file, "base64");
    const [num, den = 1] = String(source.output.fps).split("/").map(Number);
    const data = {
      fps: num! / den, frames,
      chapters: source.markers?.map(m => [m.at, m.chapter || m.id]) ?? [],
      layers: source.tracks.flatMap(track => track.clips.map(c => ({
        track: track.id, id: c.id, start: c.start, end: c.start + c.duration,
        kind: c.text ? "Text" : c.shape ? "Shape" : c.plane ? "Plane" : c.composition ? "Composition" : track.kind,
        depth: c.plane?.depth, tilt: c.plane?.tilt, camera: c.plane?.camera,
        position: c.position, scale: c.scale, rotation: c.rotation, opacity: c.opacity,
      }))),
    };
    const json = JSON.stringify(data).replaceAll("<", "\\u003c");
    await writeFile(html, page.replace("/*DATA*/", () => json).replace("MOVIE_DATA", () => video));
    return { html, frames };
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

const page = `<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Dukcut · Review</title>
<style>
*{box-sizing:border-box}body{background:#141518;color:#eee;margin:0 auto;padding:24px;max-width:1560px;font:15px system-ui}
header,.bar,nav{display:flex;align-items:center;gap:10px;flex-wrap:wrap}header{margin-bottom:20px}header b{font-size:23px;letter-spacing:-1px}
header span{color:#b2bac6}output{margin-left:auto;color:#a5f4cf;font:14px monospace}
main{display:grid;grid-template-columns:minmax(0,1fr) 290px;gap:20px}
section{min-width:0}figure{position:relative;margin:0 auto;width:100%;max-width:var(--fit);background:#090a0b}video{width:100%;display:block}
figure.guides:after{content:"";position:absolute;inset:5%;border:1px dashed #fff9;box-shadow:0 0 0 1px #1114;pointer-events:none}
input[type=range]{width:100%;margin:16px 0;accent-color:#94f1ce}
button,select,aside{background:#24272e;color:inherit;border:1px solid #3a3c42;border-radius:8px;padding:9px 13px;font:inherit}
button,select{cursor:pointer}button:hover,button[aria-pressed=true]{background:#39414b}button:focus-visible,input:focus-visible,select:focus-visible{outline:3px solid #9ff3db}
#play{background:#9ff3db;color:#101519;font-weight:600;min-width:92px}label{margin-left:auto}nav{margin-top:20px}
aside{max-height:80vh;overflow:auto}h2{font-size:14px;font-weight:600;color:#b6bdc9;margin:10px 0}
#layers button{display:block;width:100%;margin:6px 0;text-align:left;overflow-wrap:anywhere}
pre{white-space:pre-wrap;overflow-wrap:anywhere;font-size:12px;color:#bfdecf;max-height:320px;overflow:auto}
@media(max-width:850px){main{display:block}aside{margin-top:20px}body{padding:12px}label{margin-left:0}}
</style>
<header><b>dukcut</b><span>/ Review</span><output id="time"></output></header>
<main><section><figure><video playsinline preload="auto" aria-label="Video preview" src="data:video/mp4;base64,MOVIE_DATA"></video></figure>
<input aria-label="Frame" type="range" min="0" value="0" step="1">
<div class="bar"><button id="play">Play</button><button id="prev">−1 frame</button><button id="next">+1 frame</button>
<select aria-label="Playback speed"><option>0.25</option><option>0.5</option><option selected>1</option><option>1.5</option><option>2</option></select>
<label><input id="safe" type="checkbox"> Safe area</label></div><nav aria-label="Markers"></nav></section>
<aside><h2>Active layers</h2><div id="layers"></div><h2>Clip properties</h2><pre>Select a layer</pre></aside></main>
<script>
const {fps,frames,chapters,layers}=/*DATA*/;
const $=s=>document.querySelector(s),v=$('video'),range=$('input[type=range]');
range.max=frames-1;
let last='',picked;
function button(parent,label,onClick){
  const b=document.createElement('button');b.textContent=label;b.onclick=onClick;parent.appendChild(b);return b;
}
function update(){
  const frame=Math.min(frames-1,Math.floor(v.currentTime*fps+0.00001));
  range.value=frame;
  $('#time').textContent=(frame/fps).toFixed(3)+' s   /   '+frame+' of '+(frames-1);
  const active=layers.filter(l=>frame>=Math.round(l.start*fps)&&frame<Math.round(l.end*fps));
  const key=active.map(l=>layers.indexOf(l)).join(',');
  if(key!==last){
    last=key;$('#layers').replaceChildren();
    if(!active.includes(picked)){$('pre').textContent='Select a layer';picked=undefined;}
    for(const l of active.reverse()){
      const b=button($('#layers'),l.track+' · '+(l.id||l.kind),()=>{
        picked=l;$('pre').textContent=JSON.stringify(l,null,2);
        for(const btn of $('#layers').children)btn.setAttribute('aria-pressed',String(b===btn));
      });
      b.setAttribute('aria-pressed',String(l===picked));
    }
  }
}
function seek(frame){
  v.pause();v.currentTime=(Math.min(frames-1,Math.max(0,frame))+0.01)/fps;update();
}
function toggle(){if(v.paused)v.play();else v.pause()}
$('#play').onclick=toggle;$('#prev').onclick=()=>seek(+range.value-1);$('#next').onclick=()=>seek(+range.value+1);
range.oninput=()=>seek(+range.value);$('select').onchange=e=>v.playbackRate=+e.target.value;
$('#safe').onchange=e=>$('figure').classList.toggle('guides',e.target.checked);
v.onplay=()=>{$('#play').textContent='Pause';requestAnimationFrame(tick)};
function tick(){update();if(!v.paused)requestAnimationFrame(tick)}
v.onpause=()=>{$('#play').textContent='Play';update()};function fit(){
  if(v.videoHeight)$('figure').style.setProperty('--fit',(68*v.videoWidth/v.videoHeight)+'vh');
  update();
}
v.onloadedmetadata=fit;
for(const [time,name] of chapters)button($('nav'),name,()=>seek(Math.round(time*fps)));
document.onkeydown=e=>{
  if(e.target.matches('input,select,button')||e.altKey||e.ctrlKey||e.metaKey)return;
  if(e.code==='Space')toggle();else if(e.key==='ArrowRight')seek(+range.value+1);else if(e.key==='ArrowLeft')seek(+range.value-1);else return;
  e.preventDefault();
};
fit();
</script></html>`;
