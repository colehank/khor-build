// Static migration inventory. Counts are JSX call sites, not runtime controls.
import {execFileSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import ts from 'typescript';

const gui=fileURLToPath(new URL('..',import.meta.url));
const files=execFileSync('rg',['--files','src','-g','*.tsx'],{cwd:gui,encoding:'utf8'}).trim().split('\n').sort();
const rows=[];
for(const file of files){
 const source=ts.createSourceFile(file,readFileSync(`${gui}/${file}`,'utf8'),ts.ScriptTarget.Latest,true,ts.ScriptKind.TSX);
 const imports=new Map();
 for(const node of source.statements){
  if(!ts.isImportDeclaration(node)||!ts.isStringLiteral(node.moduleSpecifier))continue;
  const module=node.moduleSpecifier.text,bindings=node.importClause?.namedBindings;
  if(bindings&&ts.isNamedImports(bindings))for(const item of bindings.elements)imports.set(item.name.text,{module,export:item.propertyName?.text??item.name.text});
 }
 function visit(node){
  if(ts.isJsxOpeningElement(node)||ts.isJsxSelfClosingElement(node)){
   const tag=node.tagName.getText(source),imported=imports.get(tag);
   if(imported?.module==='glisse'||['button','input','select','textarea'].includes(tag)||/^(Button|Input|SearchField|Switch|SwitchRow|Slider|SegmentedControl|Checkbox|RadioGroup|Stepper|Select|Combobox|Progress|Spinner|Glass\w*|AppMenu|ActionMenu|PointContextMenu|TaskOverlay|Dialog\w*|DropdownMenu\w*|PopupButton|MultiPopup|Popover\w*|ContextMenu\w*)$/.test(tag)){
    const attrs={};
    for(const attr of node.attributes.properties)if(ts.isJsxAttribute(attr)){
     const name=attr.name.getText(source);
     if(['type','role','variant','size','className','aria-label'].includes(name)||name.startsWith('data-'))attrs[name]=attr.initializer?.getText(source)??true;
    }
    rows.push({file,line:source.getLineAndCharacterOfPosition(node.getStart(source)).line+1,tag,from:imported?.module??'native/local',export:imported?.export,attrs});
   }
  }
  ts.forEachChild(node,visit);
 }
 visit(source);
}
const counts={};
for(const row of rows){const name=`${row.from}:${row.tag}`;counts[name]=(counts[name]??0)+1;}
if(process.argv.includes('--json'))console.log(JSON.stringify({sourceFiles:files.length,counts,rows},null,2));
else{
 console.log(`${files.length} TSX files; counts are static JSX call sites`);
 for(const [name,count]of Object.entries(counts).sort((a,b)=>b[1]-a[1]))console.log(`${String(count).padStart(4)} ${name}`);
}
