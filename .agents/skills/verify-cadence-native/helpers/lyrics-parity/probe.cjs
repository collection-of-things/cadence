const {app,BrowserWindow}=require('electron');
app.setPath('userData',require('fs').mkdtempSync(require('os').tmpdir()+'/lyrics-css-'));
app.commandLine.appendSwitch('mute-audio');
app.whenReady().then(async()=>{
 const win=new BrowserWindow({show:false,webPreferences:{offscreen:true}});
 await win.loadURL('data:text/html,<p>Test</p>');
 console.log(await win.webContents.executeJavaScript(`(()=>{
 const p=document.querySelector('p'), results=[];
 for(const [a,b] of [['blur(1px)','drop-shadow(0 0 14px oklch(0 0 0 / .4))'],['none','drop-shadow(0 0 14px oklch(0 0 0 / .4))'],['drop-shadow(0 0 14px black)','blur(1px)']]){
 p.style.cssText='filter:'+a+';color:oklch(1 0 0 / .46);transform:none';
 const cs=getComputedStyle(p); void cs.filter;
 Object.assign(p.style,{transition:'all 810ms linear',filter:b,color:'oklch(.6 .15 30)',transform:'scale(1.04)'});
 const animations=p.getAnimations();
 for(const t of [0,405,810]){
 for(const anim of animations){anim.pause();anim.currentTime=t}
 results.push([a,t,cs.filter,cs.color,cs.transform]);
 }
 for(const anim of animations)anim.cancel();
 }
 return results;
 })()`));
}).finally(()=>app.quit());
