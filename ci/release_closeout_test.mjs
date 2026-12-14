#!/usr/bin/env node
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { chmodSync, mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync, symlinkSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { digest } from './release_receipt_transaction.mjs';
// Exercise the expression used by the PowerShell workflow, including its
// case-sensitive operator and strict end-of-input behavior.
const workflow=readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../.github/workflows/ait-release-winget-discovery.yml'), 'utf8');
const guard=workflow.match(/\$env:RELEASE_ID\s+(-cnotmatch)\s+'([^']+)'/);
assert.ok(guard, 'discovery must use a case-sensitive release-family guard');
const releaseFamilyPattern=new RegExp(guard[2]);
for (const id of ['REL-FAM-79B1908F60843FE4', 'REL-FAM-0123456789ABCDEF', 'REL-FAM-0000000000000000']) {
 assert.equal(releaseFamilyPattern.test(id), true, `valid family: ${JSON.stringify(id)}`);
}
for (const id of ['', 'REL-FAM1234', 'REL-0123456789ABCDEF', 'REL-FAM-0123456789ABCDE', 'REL-FAM-0123456789ABCDEF0', 'REL-FAM-0123456789ABCDEG', 'REL-FAM-0123456789abcdef', 'rel-fam-0123456789ABCDEF', ' REL-FAM-0123456789ABCDEF', 'REL-FAM-0123456789ABCDEF ', 'REL-FAM-0123456789ABCDEF\n', 'REL-FAM-0123456789ABCDEF\r\n', 'REL-FAM-0123456789ABCDEF\u2028', 'REL-FAM-0123456789ABCDEF\u0000']) {
 assert.equal(releaseFamilyPattern.test(id), false, `invalid family: ${JSON.stringify(id)}`);
}
const root=mkdtempSync(path.join(os.tmpdir(),'ait-closeout-test-'));
const write=(name,obj)=>{const f=path.join(root,name);mkdirSync(path.dirname(f),{recursive:true});writeFileSync(f,JSON.stringify(obj)+'\n');};
const sha=name=>createHash('sha256').update(readFileSync(path.join(root,name))).digest('hex');
const closeoutFile=fileURLToPath(new URL('./release_closeout.mjs',import.meta.url));
const run=(version='1.1.4',entry=closeoutFile)=>spawnSync(process.execPath,[entry,'--records-root',root,'--version',version,'--output',path.join(root,'release-closeout.json')],{encoding:'utf8'});
try{
 const release={id:'REL-FAM-0123456789ABCDEF',version:'1.1.4'};
 write('candidate.json',{release,status:'ready_for_immutable_tag'});
 write('web-admission/web-admission.json',{release_id:release.id,status:'admitted'});
 write('public-tag/receipt.json',{kind:'tag',status:'complete'});
 write('endpoints.json',{release});write('operator-status.json',{release,status:'published_readback_complete'});
 write('winget-submission.json',{contract:'ait.release.winget-submission/v1',version:'1.1.4',status:'submitted',pull_request:{number:42}});
 write('latest-alias-cache/cache.json',{contract:'ait.release.artifact-cache/v1',status:'complete'});
 assert.notEqual(run().status,0);assert.equal(existsSync(path.join(root,'release-closeout.json')),false);
 const merge={contract:'ait.release.winget-status/v1',version:'1.1.4',status:'submitted',submission_sha256:sha('winget-submission.json'),pull_request:{number:42,merge_commit_sha:'a'.repeat(40)}};
 const discovery={contract:'ait.release.winget-discovery/v1',version:'1.1.4',release_id:release.id,status:'pending',submission_sha256:merge.submission_sha256,merge_commit_sha:'a'.repeat(40)};
 write('winget-status.json',merge);write('winget-discovery-cache/payload/winget-discovery.json',discovery);
 assert.notEqual(run().status,0);
 merge.status='merged';write('winget-status.json',merge);assert.notEqual(run().status,0);
 discovery.status='discoverable';discovery.version='1.1.3';write('winget-discovery-cache/payload/winget-discovery.json',discovery);assert.notEqual(run().status,0);
 discovery.version='1.1.4';write('winget-discovery-cache/payload/winget-discovery.json',discovery);assert.notEqual(run().status,0);
 const installation={...discovery,contract:'ait.release.winget-installation/v1',status:'installed_verified',source:'winget',package_id:'Weita.AitNative',architecture:'x64',scope:'user',fresh_host:true,commands:['ait','ait-server','ait-runner'].map(name=>({name,reported_version:`${name} 1.1.4`,sha256:'b'.repeat(64)}))};
 for(const [key,value] of Object.entries({status:'pending',version:'1.1.3',release_id:'wrong-family',submission_sha256:'0'.repeat(64),merge_commit_sha:'0'.repeat(40),source:'local',architecture:'arm64',fresh_host:false,commands:[]})) {
   write('winget-discovery-cache/payload/winget-installation.json',{...installation,[key]:value});assert.notEqual(run().status,0,key);
 }
 write('winget-discovery-cache/payload/winget-installation.json',installation);assert.equal(run().status,0);
 const output=path.join(root,'release-closeout.json');
 const historical=JSON.parse(readFileSync(output));
 assert.equal(historical.status,'published');
 assert.equal(historical.web_admission,'admitted');
 assert.equal(run().status,73);
 rmSync(output);

 const head='a'.repeat(40), repository='owner/repository', runId=1234;
 const selected={...release,version:'1.2.1',channel:'stable',tag:'v1.2.1',prior_version:'1.2.0',repository,source_commit:head};
 const candidate={contract:'ait.release.operator.pre-tag-candidate-binding/v1',status:'ready_for_immutable_tag',release:selected,
   qualification:{workflow_run_id:runId,workflow_run_attempt:1,workflow_control_commit:head,clean_host_rows:32,tag_state_at_closeout:'absent'}};
 const candidatePath=path.join(root,'candidate.json');
 write('candidate.json',candidate);
 write('endpoints.json',{release:selected});write('operator-status.json',{release:selected,status:'published_readback_complete'});
 write('winget-submission.json',{contract:'ait.release.winget-submission/v1',version:selected.version,status:'submitted',pull_request:{number:42}});
 merge.version=selected.version;merge.submission_sha256=sha('winget-submission.json');
 write('winget-status.json',merge);
 Object.assign(discovery,{version:selected.version,submission_sha256:merge.submission_sha256});
 write('winget-discovery-cache/payload/winget-discovery.json',discovery);
 write('winget-discovery-cache/payload/winget-installation.json',{...installation,version:selected.version,
   submission_sha256:merge.submission_sha256,commands:installation.commands.map(row=>({...row,reported_version:`${row.name} ${selected.version}`}))});
 rmSync(path.join(root,'web-admission'),{recursive:true});
 assert.match(run(selected.version).stderr,/Web admission is missing/);
 const {id,version,channel,tag,prior_version}=selected;
 const acceptedRelease={version,channel,prior_version};
 const accepted={contract:'ait.release.accepted-input/v1',release:acceptedRelease,records_root:root,
   web_admission:'owner-deferred',github_repository:repository};
 const acceptedFile='accepted-input.json', specFile='release-spec.json', preparationFile='preparation-state.json';
 const recipeFile='stable-conductor.recipe.json', planFile='conductor-plan.json';
 const acceptedPath=path.join(root,acceptedFile), recipePath=path.join(root,recipeFile);
 const preparation={contract:'ait.release.preparation-state/v1',status:'prepared',version,accepted_input:acceptedPath,steps:{}};
 const spec={contract:'ait.release.conductor-spec/v1',release:acceptedRelease,records_root:root,web_admission:'owner-deferred',
   values:{github_repository:repository,accepted_input_path:acceptedPath}};
 const qualification='qualify-frozen-candidate';
 const headPath=path.join(root,'public-final/head.txt');
 mkdirSync(path.dirname(headPath));
 writeFileSync(headPath,head+'\n');
 const planned={id:qualification,type:'github_workflow',repository,workflow:'ait-release-pre-tag-qualification.yml',
   head_sha_path:headPath,bind:{outputs:[candidatePath]}};
 const phaseIds=['source_preflight','component_release','candidate_freeze','public_qualification','candidate_admission',
   'component_receipts','clean_host_qualification','web_admission','tag','protected_promotion','endpoint_publication',
   'winget_submission','latest_alias','closeout'];
 write(recipeFile,{contract:'ait.release.conductor-recipe/v1',phases:phaseIds.map(id=>({id,actions:id==='clean_host_qualification'?[{
   ...planned,repository:'{{values.github_repository}}',head_sha_path:'{{records_root}}/public-final/head.txt',
   bind:{outputs:['{{records_root}}/candidate.json']}}]:[{id:id+'-recipe'}]}))});
 const plan={contract:'ait.release.conductor-plan/v1',records_root:root,release:{...acceptedRelease,tag},web_admission:'owner-deferred',
   source:{recipe_path:recipePath,recipe_sha256:sha(recipeFile)},
   phases:phaseIds.map(id=>({id,actions:id==='clean_host_qualification'?[planned]:id==='web_admission'?[]:[{id:id+'-recipe'}]}))};
 const checkpointFile=`conductor-checkpoints/${qualification}.json`, receiptFile=`conductor-receipts/${qualification}.json`;
 chmodSync(candidatePath,0o600);
 const checkpointDigest=createHash('sha256').update(`f\0.\0${0o600}\0`).update(readFileSync(candidatePath)).digest('hex');
 const action={id:qualification,status:'complete',run_id:runId,head_sha:head,outputs:{[candidatePath]:checkpointDigest}};
 function writePrepared(input) {
   write(acceptedFile,input);
   const acceptedSha=sha(acceptedFile);
   spec.values.accepted_input_sha256=acceptedSha;
   preparation.steps.compile_accepted_input={status:'pass',path:acceptedPath,sha256:acceptedSha};
   write(specFile,spec);write(preparationFile,preparation);
   Object.assign(plan.source,{spec_sha256:sha(specFile),preparation_sha256:sha(preparationFile)});
 }
 function writeExecution(completed=action,webStatus='owner-deferred',...hostedActions) {
   write(planFile,plan);
   const planSha=sha(planFile);
   write('conductor-state.json',{contract:'ait.release.conductor-state/v1',release:plan.release,plan_sha256:planSha,
     phases:plan.phases.map(({id,actions})=>({id,status:id==='web_admission'?webStatus:'complete',
       actions:actions.map(row=>row.id===qualification?completed:hostedActions.find(action=>action.id===row.id)??{id:row.id,status:'complete'})}))});
   write(checkpointFile,{plan_sha256:planSha,action:completed});
   write(receiptFile,{contract:'ait.release.action-receipt/v1',plan_sha256:planSha,release:plan.release,
     bindings:{'{run_id}':completed.run_id,'{head_sha}':completed.head_sha},outputs:Object.entries(completed.outputs).map(([path,sha256])=>({path,sha256}))});
 }
 writePrepared(accepted);writeExecution(action,'complete');
 assert.match(run(selected.version).stderr,/exact conductor plan and qualified candidate/);
 for(const fields of [{run_id:undefined},{run_id:runId+1},{head_sha:undefined},{head_sha:'f'.repeat(40)}]) {
   writeExecution({...action,...fields});
   assert.match(run(selected.version).stderr,/exact clean-host workflow run and head/);
 }
 writeExecution();
 rmSync(path.join(root,specFile));
 assert.match(run(selected.version).stderr,/compiled release spec is missing/);
 writePrepared(accepted);
 write(specFile,{...spec,web_admission:undefined});
 assert.match(run(selected.version).stderr,/exact prepared disposition/);
 writePrepared({...accepted,web_admission:undefined});writeExecution();
 assert.match(run(selected.version).stderr,/exact prepared disposition/);
 writePrepared(accepted);
 const recipeSha=plan.source.recipe_sha256;
 delete plan.source.recipe_sha256;writeExecution();
 assert.match(run(selected.version).stderr,/exact prepared disposition/);
 plan.source.recipe_sha256=recipeSha;
 writeExecution();
 write('candidate.json',{...candidate,release:{...selected,id:'REL-FAM-FFFFFFFFFFFFFFFF'}});
 assert.match(run(selected.version).stderr,/exact conductor plan and qualified candidate/);
 write('candidate.json',candidate);
 const deferred=run(selected.version);
 assert.equal(deferred.status,0,deferred.stderr);
 const closeout=JSON.parse(readFileSync(output));
 assert.deepEqual(closeout.release,{id,version:selected.version,tag:selected.tag});
 assert.equal(closeout.web_admission,'owner-deferred');
 assert.deepEqual(closeout.evidence.slice(0,8).map(row=>row.path),
   ['candidate.json',planFile,checkpointFile,specFile,acceptedFile,preparationFile,receiptFile,'public-final/head.txt']);
 assert(!closeout.evidence.some(row=>row.path.startsWith('web-admission/')));

 rmSync(output);
 const nextSelected={...release,version:'1.2.2',channel:'stable',tag:'v1.2.2',prior_version:'1.2.1',repository,source_commit:head};
 const nextCandidate={...candidate,release:nextSelected};
 write('candidate.json',nextCandidate);
 chmodSync(candidatePath,0o600);
 const nextDigest=createHash('sha256').update(`f\0.\0${0o600}\0`).update(readFileSync(candidatePath)).digest('hex');
 const nextAction={...action,outputs:{[candidatePath]:nextDigest}};
 write('endpoints.json',{release:nextSelected});write('operator-status.json',{release:nextSelected,status:'published_readback_complete'});
 write('winget-submission.json',{contract:'ait.release.winget-submission/v1',version:nextSelected.version,status:'submitted',pull_request:{number:42}});
 merge.version=nextSelected.version;merge.submission_sha256=sha('winget-submission.json');
 write('winget-status.json',merge);
 Object.assign(discovery,{version:nextSelected.version,submission_sha256:merge.submission_sha256});
 write('winget-discovery-cache/payload/winget-discovery.json',discovery);
 write('winget-discovery-cache/payload/winget-installation.json',{...installation,version:nextSelected.version,
   submission_sha256:merge.submission_sha256,commands:installation.commands.map(row=>({...row,reported_version:`${row.name} ${nextSelected.version}`}))});
 accepted.release={version:nextSelected.version,channel:nextSelected.channel,prior_version:nextSelected.prior_version};
 spec.release=accepted.release;
 preparation.version=nextSelected.version;
 plan.release={...accepted.release,tag:'v1.2.1'};
 writePrepared(accepted);writeExecution(nextAction);
 assert.match(run(nextSelected.version).stderr,/only for stable 1\.2\.1/);
 plan.release={...accepted.release,tag:nextSelected.tag};
 writePrepared(accepted);writeExecution(nextAction);
 write(receiptFile,{contract:'ait.release.action-receipt/v1',plan_sha256:sha(planFile),release:plan.release,
   bindings:{'{run_id}':nextAction.run_id,'{head_sha}':nextAction.head_sha},outputs:[{path:candidatePath,sha256:nextDigest}]});
 const deferred122=run(nextSelected.version);
 assert.equal(deferred122.status,0,deferred122.stderr);
 const closeout122=JSON.parse(readFileSync(output));
 assert.deepEqual(closeout122.release,{id,version:nextSelected.version,tag:nextSelected.tag});
 assert.equal(closeout122.web_admission,'owner-deferred');

 // Mixed-version BOM closeout: family=1.2.2, ait=1.2.2, ait-server=1.2.1, ait-runner=1.2.1
 rmSync(output);
 const bomComponentVersions={ait:'1.2.2','ait-server':'1.2.1','ait-runner':'1.2.1','ait-python':'1.2.2','ait-node':'1.2.2'};
 write('endpoints.json',{release:nextSelected,component_versions:bomComponentVersions});
 assert.notEqual(run(nextSelected.version).status,0,'mismatched BOM winget-installation must fail closed');
 write('winget-discovery-cache/payload/winget-installation.json',{...installation,version:nextSelected.version,
   submission_sha256:merge.submission_sha256,commands:[
     {name:'ait',reported_version:'ait 1.2.2',sha256:'b'.repeat(64)},
     {name:'ait-server',reported_version:'ait-server 1.2.1',sha256:'b'.repeat(64)},
     {name:'ait-runner',reported_version:'ait-runner 1.2.1',sha256:'b'.repeat(64)},
   ]});
 const bomCloseout=run(nextSelected.version);
 assert.equal(bomCloseout.status,0,bomCloseout.stderr);
 assert.equal(JSON.parse(readFileSync(output)).status,'published');

 rmSync(output);
 const originalPath=path.join(root,'original-proof');
 const originalSpec=`original-proof/${specFile}`;
 const originalAccepted=`original-proof/${acceptedFile}`;
 const originalPreparation=`original-proof/${preparationFile}`;
 const originalPlan=`original-proof/${planFile}`;
 const originalHead='original-proof/public-final/head.txt';
 mkdirSync(path.dirname(path.join(root,originalHead)),{recursive:true});
 writeFileSync(path.join(root,originalHead),head+'\n');
 const originalAcceptedPath=path.join(root,originalAccepted);
 write(originalAccepted,{...accepted,records_root:originalPath});
 write(originalSpec,{...spec,records_root:originalPath,values:{...spec.values,accepted_input_path:originalAcceptedPath,accepted_input_sha256:sha(originalAccepted)}});
 write(originalPreparation,{...preparation,accepted_input:originalAcceptedPath,steps:{compile_accepted_input:{status:'pass',path:originalAcceptedPath,sha256:sha(originalAccepted)}}});
 write(originalPlan,{...plan,records_root:originalPath,source:{...plan.source,spec_sha256:sha(originalSpec)}});
 const hostedHead='c'.repeat(40);
 const reviewedQualification={...nextCandidate.qualification,workflow_control_commit:hostedHead,
   candidate_artifact_id:810,aggregate_artifact_id:811,candidate_artifact_digest:'sha256:'+'1'.repeat(64),aggregate_artifact_digest:'sha256:'+'2'.repeat(64)};
 plan.source={...plan.source,spec_sha256:sha(originalSpec),preparation_sha256:sha(originalPreparation),
   control_files:{[path.join(root,originalPlan)]:sha(originalPlan),[path.join(root,originalHead)]:sha(originalHead)},
   reviewed_control:{head:hostedHead,source:head,original_records_root:originalPath}};
 const caches=['candidate-cache','aggregate-cache'];
 for(const cache of caches) write(`${cache}/cache.json`,{status:'complete'});
 const cachePaths=caches.map(cache=>path.join(root,cache));
 plan.phases=[{id:'clean_host_qualification',actions:[{...planned,head_sha_path:undefined,head_sha:hostedHead,bind:{outputs:[candidatePath,...cachePaths]}}]},
   {id:'web_admission',actions:[]},{id:'protected_promotion',actions:[{id:'run-protected-promotion'}]}];
 write('candidate.json',{...nextCandidate,qualification:reviewedQualification});
 const reviewedDigest=createHash('sha256').update(`f\0.\0${0o600}\0`).update(readFileSync(candidatePath)).digest('hex');
 const reviewedAction={...nextAction,head_sha:hostedHead,run_attempt:1,outputs:{[candidatePath]:reviewedDigest,
   ...Object.fromEntries(cachePaths.map(file=>[file,digest(file)]))}};
 writeExecution({...reviewedAction,run_attempt:2});
 assert.match(run(nextSelected.version).stderr,/exact clean-host workflow run and head/);
 writeExecution(reviewedAction);
 write('public-tag/receipt.json',{kind:'tag',status:'complete',head_sha:head});
 write('endpoints.json',{release:nextSelected,component_versions:bomComponentVersions,pre_tag_qualification:{...reviewedQualification,aggregate_artifact_id:812}});
 assert.match(run(nextSelected.version).stderr,/exact tagged source and clean-host artifacts/);
 write('endpoints.json',{release:nextSelected,component_versions:bomComponentVersions,pre_tag_qualification:reviewedQualification});
 const reviewedCloseout=run(nextSelected.version);
 assert.equal(reviewedCloseout.status,0,reviewedCloseout.stderr);
 rmSync(output);
 const current={...nextSelected,version:'1.2.3',prior_version:'1.2.2',tag:'v1.2.3',python_version:'1.2.3'};
 const correctTag={contract:'ait.release.public-source/v1',kind:'tag',status:'complete',head_sha:head};
 write('public-tag/receipt.json',correctTag);
 write('operator-status.json',{release:current,status:'published_readback_complete'});
 write('winget-submission.json',{contract:'ait.release.winget-submission/v1',version:current.version,status:'submitted',pull_request:{number:42}});
 merge.version=current.version;merge.submission_sha256=sha('winget-submission.json');
 write('winget-status.json',merge);
 Object.assign(discovery,{version:current.version,submission_sha256:merge.submission_sha256});
 write('winget-discovery-cache/payload/winget-discovery.json',discovery);
 write('winget-discovery-cache/payload/winget-installation.json',{...installation,version:current.version,
   submission_sha256:merge.submission_sha256,commands:installation.commands.map(row=>({...row,reported_version:`${row.name} ${current.version}`}))});

 const aliasId='promote-latest-aliases', aliasRunId=5100, artifactId=7000, aliasAttempt=2;
 const aliasWorkflow='ait-release-latest-alias.yml', cache='latest-alias-cache', cacheRoot=path.join(root,cache);
 const aliasName=`ait-release-latest-alias-${current.id}`;
 const makeReceipt=(runId,headSha,outputs)=>({contract:'ait.release.action-receipt/v1',plan_sha256:sha(planFile),
   release:plan.release,bindings:{'{run_id}':runId,'{head_sha}':headSha},outputs});
 accepted.release={version:current.version,channel:current.channel,prior_version:current.prior_version};
 spec.release=accepted.release;
 preparation.version=current.version;
 plan.release={...accepted.release,tag:current.tag};
 delete plan.source.reviewed_control;
 delete plan.source.control_files;
 writePrepared(accepted);
 const plannedAlias={id:aliasId,type:'github_workflow',repository,workflow:aliasWorkflow,
   head_sha_path:headPath,bind:{outputs:[cacheRoot]}};
 const discoverId='discover-winget', discoverWorkflow='ait-release-winget-discovery.yml';
 const discoverCache='winget-discovery-cache', discoverRoot=path.join(root,discoverCache);
 const discoverRunId=5200, discoverArtifactId=7100, discoveryAttempt=1;
 const discoverName=`ait-winget-discovery-${current.version}`;
 const plannedDiscovery={id:discoverId,type:'github_workflow',repository,workflow:discoverWorkflow,
   head_sha_path:headPath,bind:{outputs:[discoverRoot]}};
 const discoveryRun={id:discoverRunId,run_attempt:discoveryAttempt,path:`.github/workflows/${discoverWorkflow}`,head_branch:'main',
   head_sha:head,event:'workflow_dispatch',status:'completed',conclusion:'success',run_started_at:'2026-12-13T02:00:00Z'};
 const discoveryArchive=`${discoverCache}/artifact.zip`;
 const zipped=spawnSync('zip',['-q','-j',path.join(root,discoveryArchive),path.join(discoverRoot,'payload/winget-discovery.json'),
   path.join(discoverRoot,'payload/winget-installation.json')],{encoding:'utf8'});
 assert.equal(zipped.status,0,zipped.stderr);
 const discoveryArtifact={id:discoverArtifactId,name:discoverName,expired:false,created_at:'2026-12-13T02:10:00Z',
   workflow_run:{id:discoverRunId,head_sha:head},digest:`sha256:${sha(discoveryArchive)}`};
 write(`${discoverCache}/cache.json`,{contract:'ait.release.artifact-cache/v1',status:'complete',repository,artifact_name:discoverName,
   artifact_id:discoverArtifactId,workflow_run_id:discoverRunId});
 write(`${discoverCache}/run.json`,discoveryRun);
 write(`${discoverCache}/artifact.json`,discoveryArtifact);
 const currentOrdinaryPhases=phaseIds.map(id=>({id,
   actions:id==='clean_host_qualification'?[{...planned,bind:{outputs:[candidatePath,...cachePaths]}}]:
     id==='web_admission'?[]:id==='latest_alias'?[plannedAlias]:id==='closeout'?[plannedDiscovery]:[{id:id+'-recipe'}]}));
 const aliasRelease={id:current.id,version:current.version,tag:current.tag,channel:current.channel,
   python_version:current.python_version,source_commit:current.source_commit};
 const runFile=`${cache}/run.json`, artifactFile=`${cache}/artifact.json`, cacheFile=`${cache}/cache.json`;
 const applyFile=`${cache}/payload/apply.json`, readbackFile=`${cache}/payload/readback.json`;
 const archiveFile=`${cache}/artifact.zip`, archivePath=path.join(root,archiveFile);
 function writeArchive() {
   rmSync(archivePath,{force:true});
   const zip=spawnSync('zip',['-q','-j',archivePath,path.join(root,applyFile),path.join(root,readbackFile)],{encoding:'utf8'});
   assert.equal(zip.status,0,zip.stderr);
 }
 const assemblyTools=path.join(root,'assembly-tools');
 mkdirSync(assemblyTools);
 const assemblyCloseout=path.join(assemblyTools,'release_closeout.mjs');
 writeFileSync(assemblyCloseout,readFileSync(closeoutFile));
 for (const file of ['release_clean_host.mjs','release_product_acceptance.mjs','release_receipt_transaction.mjs']) {
   symlinkSync(fileURLToPath(new URL(`./${file}`,import.meta.url)),path.join(assemblyTools,file));
 }
 // Only the independently tested immutable plan verifier is isolated here.
 // The real closeout still reads and checks all of its planned evidence.
 writeFileSync(path.join(assemblyTools,'release_d_assembly_plan.mjs'),
   `export function verifyAssemblyPlan() {
     return {product:${JSON.stringify(head)},qualificationControl:${JSON.stringify(hostedHead)}};
   }\n`);
 for (const mode of ['ordinary','reviewed','assembly']) {
   const reviewed=mode==='reviewed', assembly=mode==='assembly';
   const controlHead=mode==='ordinary'?head:hostedHead;
   if (mode!=='ordinary') {
     write(originalAccepted,{...accepted,records_root:originalPath});
     write(originalSpec,{...spec,records_root:originalPath,values:{...spec.values,accepted_input_path:originalAcceptedPath,accepted_input_sha256:sha(originalAccepted)}});
     write(originalPreparation,{...preparation,accepted_input:originalAcceptedPath,steps:{compile_accepted_input:{status:'pass',path:originalAcceptedPath,sha256:sha(originalAccepted)}}});
     write(originalPlan,{...plan,records_root:originalPath,
       phases:currentOrdinaryPhases,source:{...plan.source,spec_sha256:sha(originalSpec)}});
     plan.source={...plan.source,spec_sha256:sha(originalSpec),preparation_sha256:sha(originalPreparation),
       control_files:{[path.join(root,originalPlan)]:sha(originalPlan),[path.join(root,originalHead)]:sha(originalHead)}};
     if (reviewed) plan.source.reviewed_control={head:controlHead,source:head,original_records_root:originalPath};
     else {
       delete plan.source.reviewed_control;
       plan.source.assembly_recovery={origin:originalPath,qualificationControl:controlHead};
       plan.source.control_files[headPath]=sha('public-final/head.txt');
     }
     plan.phases=[{id:'clean_host_qualification',actions:[{...planned,head_sha_path:undefined,head_sha:controlHead,
       ...(assembly ? {head_branch:'release-123-d-assembly'} : {}), bind:{outputs:[candidatePath,...cachePaths]}}]},
       {id:'web_admission',actions:[]},
       {id:'latest_alias',actions:[reviewed ? {...plannedAlias,head_sha_path:undefined,head_sha:controlHead,head_branch:'main'} : plannedAlias]},
       ...currentOrdinaryPhases.filter(phase=>phase.id==='closeout')];
   } else {
     plan.phases=currentOrdinaryPhases;
   }
   const qualification={...reviewedQualification,workflow_control_commit:controlHead};
   const dBinding=assembly ? {source_dossier:{workflow_run_id:7001,workflow_run_attempt:1},
     candidate_authority:{sha256:'d'.repeat(64),record:{assembly_recovery:{product:head}}}} : {};
   if (assembly) {
     write('receipts.json',dBinding);
     plan.source.control_files[path.join(root,'receipts.json')]=sha('receipts.json');
   }
   write('endpoints.json',{release:current,pre_tag_qualification:qualification});
   const currentCandidate={...candidate,release:current,qualification,...dBinding};
   write('candidate.json',currentCandidate);
   chmodSync(candidatePath,0o600);
   const completed={...nextAction,head_sha:controlHead,run_attempt:1,outputs:{[candidatePath]:digest(candidatePath),
     ...Object.fromEntries(cachePaths.map(file=>[file,digest(file)]))}};
   const aliasHead=reviewed?controlHead:head;
   const aliasRun={id:aliasRunId,run_attempt:aliasAttempt,path:`.github/workflows/${aliasWorkflow}`,head_branch:'main',
     head_sha:aliasHead,status:'completed',conclusion:'success',run_started_at:'2026-12-13T01:00:00Z'};
   const publication={contract:'ait.release.latest-alias/v1',release:aliasRelease,
     source_evidence:{endpoint_config_sha256:sha('endpoints.json'),operator_status_sha256:sha('operator-status.json')}};
   const binding={contract:'ait.release.artifact-cache/v1',status:'complete',repository,artifact_name:aliasName,
     artifact_id:artifactId,workflow_run_id:aliasRunId};
   const artifact={id:artifactId,name:aliasName,expired:false,created_at:'2026-12-13T01:10:00Z',
     workflow_run:{id:aliasRunId,head_sha:aliasHead}};
   const apply={...publication,status:'promoted_and_read_back'}, readback={...publication,status:'verified'};
   const writeAlias=(cacheRecord=binding,runRecord=aliasRun,artifactFields={},readbackRecord=readback)=>{
     write(cacheFile,cacheRecord);write(runFile,runRecord);
     write(applyFile,apply);write(readbackFile,readbackRecord);
     writeArchive();
     write(artifactFile,{...artifact,digest:`sha256:${sha(archiveFile)}`,...artifactFields});
   };
   const sealAlias=(qualificationAction=completed)=>{
     const alias={id:aliasId,status:'complete',run_id:aliasRunId,run_attempt:aliasAttempt,
       head_sha:aliasHead,outputs:{[cacheRoot]:digest(cacheRoot)}};
     const discover={id:discoverId,status:'complete',run_id:discoverRunId,run_attempt:discoveryAttempt,
       head_sha:head,outputs:{[discoverRoot]:digest(discoverRoot)}};
     writeExecution(qualificationAction,'owner-deferred',alias,discover);
     write(`conductor-checkpoints/${aliasId}.json`,{plan_sha256:sha(planFile),action:alias});
     const aliasReceipt=makeReceipt(aliasRunId,aliasHead,[{path:cacheRoot,sha256:digest(cacheRoot)}]);
     aliasReceipt.bindings['{run_attempt}']=aliasAttempt;
     write(`conductor-receipts/${aliasId}.json`,aliasReceipt);
     write(`conductor-checkpoints/${discoverId}.json`,{plan_sha256:sha(planFile),action:discover});
     const discoverReceipt=makeReceipt(discoverRunId,head,[{path:discoverRoot,sha256:digest(discoverRoot)}]);
     discoverReceipt.bindings['{run_attempt}']=discoveryAttempt;
     write(`conductor-receipts/${discoverId}.json`,discoverReceipt);
   };
   writeAlias();sealAlias();
   const runCurrent=()=>run(current.version,assembly?assemblyCloseout:closeoutFile);
   const positive=runCurrent();
   assert.equal(positive.status,0,positive.stderr);
   const evidence=JSON.parse(readFileSync(output)).evidence;
   assert.equal(evidence.find(row=>row.path===readbackFile)?.sha256,sha(readbackFile));
   assert.equal(evidence.filter(row=>row.path===planFile).length,1);
   rmSync(output);
   if (assembly) {
     write('candidate.json',{...currentCandidate,qualification:{...qualification,workflow_control_commit:head}});
     sealAlias({...completed,head_sha:head,outputs:{...completed.outputs,[candidatePath]:digest(candidatePath)}});
     assert.match(runCurrent().stderr,/exact clean-host workflow run and head/);
     write('candidate.json',{...currentCandidate,release:{...current,source_commit:hostedHead}});
     sealAlias({...completed,outputs:{...completed.outputs,[candidatePath]:digest(candidatePath)}});
     assert.match(runCurrent().stderr,/exact clean-host workflow run and head/);
     write('candidate.json',currentCandidate);
     sealAlias();
   }
   if (!reviewed) {
     assert.equal(evidence.find(row=>row.path===discoveryArchive)?.sha256,sha(discoveryArchive));
     write(`${discoverCache}/run.json`,{...discoveryRun,run_attempt:2});sealAlias();
     assert.match(runCurrent().stderr,/WinGet discovery workflow run or artifact differs/);
     write(`${discoverCache}/run.json`,discoveryRun);
     write(`${discoverCache}/artifact.json`,{...discoveryArtifact,digest:`sha256:${'0'.repeat(64)}`});sealAlias();
     assert.match(runCurrent().stderr,/WinGet discovery workflow run or artifact differs/);
     write(`${discoverCache}/artifact.json`,discoveryArtifact);sealAlias();
   }
   write('public-tag/receipt.json',{...correctTag,head_sha:'f'.repeat(40)});
   assert.match(runCurrent().stderr,/tagged source/);
   write('public-tag/receipt.json',correctTag);
   write(cacheFile,{...binding,artifact_id:artifactId+1});
   assert.match(runCurrent().stderr,/completed latest-alias operation/);
   for (const [cacheRecord,runRecord,artifactFields] of [
     [{...binding,workflow_run_id:aliasRunId-1},aliasRun,{}],
     [{...binding,artifact_name:'ait-release-latest-alias-REL-FAM-FFFFFFFFFFFFFFFF'},aliasRun,{}],
     [binding,{...aliasRun,run_attempt:1},{}],
     [binding,{...aliasRun,head_sha:'f'.repeat(40)},{}],
     [binding,aliasRun,{created_at:'2026-12-13T00:10:00Z'}],
     [binding,aliasRun,{digest:`sha256:${'0'.repeat(64)}`}],
   ]) {
     writeAlias(cacheRecord,runRecord,artifactFields);sealAlias();
     assert.match(runCurrent().stderr,/latest-alias workflow run or artifact differs/);
   }
   const staleRelease={...aliasRelease,id:'REL-FAM-FFFFFFFFFFFFFFFF',version:'1.2.2',tag:'v1.2.2'};
   for (const stale of [{...readback,release:staleRelease},
     {...readback,source_evidence:{...readback.source_evidence,operator_status_sha256:'0'.repeat(64)}}]) {
     writeAlias(binding,aliasRun,{},stale);sealAlias();
     assert.match(runCurrent().stderr,/latest-alias evidence differs from the published release/);
   }
   rmSync(path.join(root,readbackFile));
   assert.match(runCurrent().stderr,/latest-alias readback is missing/);
 }
 console.log('closeout pending, discovery, owner-deferred WT and exact current tag/latest-alias checks passed');
}finally{rmSync(root,{recursive:true,force:true});}
