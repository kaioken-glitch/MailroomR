var e=[{id:`update`,label:`Ask for an update`,when:{category:`support`,awaiting:`company`,minDays:2},body:`I'm following up on {{subject}}. It has been {{days|a few}} days since my last message and I haven't had an update yet. Could you let me know where things stand and when I can expect a resolution?

Thank you for your help.`},{id:`escalate`,label:`Escalate this`,when:{category:`support`,awaiting:`company`,minDays:5},body:`I have been waiting a while for a resolution to {{subject}}. Could you please escalate this to a senior team member or supervisor? A clear next step and timeline would be much appreciated.

Thank you for your understanding.`},{id:`provide`,label:`Send the details`,when:{category:`support`,awaiting:`you`},body:`Thank you for getting back to me. Here is the information you asked for:

{{details}}

Please let me know if you need anything else.`},{id:`resolved`,label:`Confirm it's resolved`,when:{category:`support`,awaiting:`you`,status:[`open`,`update`]},body:`Thank you, this has been resolved on my side. You're welcome to close {{subject}}.

I appreciate your help.`},{id:`thanks`,label:`Say thanks`,when:{category:`support`,status:[`resolved`]},body:`Thank you for resolving {{subject}}. I appreciate your help.`},{id:`reopen`,label:`Reopen this ticket`,when:{category:`support`,status:[`resolved`]},body:`The issue with {{subject}} is still not resolved. Could you please take another look?

What is still happening:
{{details}}

Thank you.`},{id:`track`,label:`Ask where my order is`,when:{category:`updates`},body:`Could you tell me where {{ref|my order}} is right now? The last update I received was "{{subject}}" and I haven't seen a newer one.

Thank you.`},{id:`delivery`,label:`Ask for a delivery date`,when:{category:`updates`},body:`Could you confirm the expected delivery date for {{ref|my order}}? If something is holding it up, please let me know what it is.

Thank you.`},{id:`ack`,label:`Thanks, got it`,when:{category:`updates`},body:`Thank you for the update. I've got it.`},{id:`refund`,label:`Request a refund`,body:`I would like to request a refund for {{ref|my order}}. Please let me know what information you need from me and how long the refund will take to process.

Thank you.`}],t=[{key:`company`,hint:`Company name`},{key:`subject`,hint:`Ticket subject`},{key:`ref`,hint:`Reference such as #4821`},{key:`name`,hint:`Your name`},{key:`days`,hint:`Days waiting`}],n=/\{\{\s*(\w+)(?:\s*\|\s*([^}]*?))?\s*\}\}/g,r=/\[[A-Za-z_]\w*\]/g;function i(e){return{company:e.company,subject:e.subject,name:e.userName,ref:e.subject.match(/#\s?[\w-]+/)?.[0].replace(/\s/g,``),days:e.daysWaiting>0?String(e.daysWaiting):void 0}}function a(e,t){let r=i(t);return e.replace(n,(e,t,n)=>r[t]||(n===void 0?`[${t}]`:n.trim()))}var o=e=>[...new Set(e.match(r)??[])];function s(e,t,n,r){return a([n&&`Hello {{company}} team,`,e,n&&`Kind regards,
{{name}}`,r.trim()].filter(Boolean).join(`

`),t)}function c(t){let n=e.filter(e=>!t.hiddenTemplates.includes(e.id));return[...t.customTemplates.filter(e=>e.label.trim()&&e.body.trim()).map(e=>({id:e.id,label:e.label,body:e.body,custom:!0})),...n]}function l(e,t){let n=e.when;return n?!(n.category&&t.category&&n.category!==t.category||n.awaiting&&t.awaiting!==n.awaiting||n.status&&!n.status.includes(t.status)||n.minDays!==void 0&&t.daysWaiting<n.minDays):!!e.custom}function u(e,t){let n=[],r=[];for(let i of e)(l(i,t)?n:r).push(i);return{suggested:n,more:r}}export{a,o as i,c as n,u as o,s as r,e as s,t};
//# sourceMappingURL=replies-CtRblFJB.js.map