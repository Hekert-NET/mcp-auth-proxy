import { build } from 'esbuild';
import { mkdir,copyFile } from 'node:fs/promises';
await mkdir('dist',{recursive:true});
await build({entryPoints:['src/app.tsx'],bundle:true,minify:true,outfile:'dist/app.js',platform:'browser',target:'es2022',define:{'process.env.NODE_ENV':'"production"'},jsx:'automatic'});
await copyFile('src/index.html','dist/index.html');
await copyFile('src/app.css','dist/app.css');
