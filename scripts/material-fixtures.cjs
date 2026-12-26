// 在构建目录生成最小解析样例，不含课程数据。Office 样例仅包含阅读器使用的部分。
const fs = require('fs'),
  path = require('path'),
  { zipSync, strToU8 } = require('fflate')
const dir = path.resolve(__dirname, '../src-tauri/target/p0fixtures')
fs.mkdirSync(dir, { recursive: true })
const png = fs.readFileSync(path.resolve(__dirname, '../src-tauri/icons/128x128.png'))
const save = (name, data) => fs.writeFileSync(dir + '/' + name, data)
const rel = (pairs) =>
  strToU8(
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
      pairs.map(([id, to]) => '<Relationship Id="' + id + '" Target="' + to + '"/>').join('') +
      '</Relationships>',
  )
const ns = ' xmlns:p="urn:p" xmlns:a="urn:a" xmlns:r="urn:r" xmlns:w="urn:w"'
save(
  '讲义.docx',
  zipSync({
    'word/document.xml': strToU8(
      '<w:document' +
        ns +
        '><w:body><w:p><w:r><w:t>课程讲义</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>单元格</w:t></w:r></w:p></w:tc></w:tr></w:tbl><a:blip r:embed="r1"/></w:body></w:document>',
    ),
    'word/_rels/document.xml.rels': rel([['r1', 'media/pic.png']]),
    'word/media/pic.png': png,
  }),
)
save(
  '课件.pptx',
  zipSync({
    'ppt/presentation.xml': strToU8(
      '<p:presentation' +
        ns +
        '><p:sldIdLst><p:sldId id="10" r:id="r2"/><p:sldId id="20" r:id="r1"/></p:sldIdLst></p:presentation>',
    ),
    'ppt/_rels/presentation.xml.rels': rel([
      ['r1', 'slides/slide1.xml'],
      ['r2', 'slides/slide2.xml'],
    ]),
    'ppt/slides/slide1.xml': strToU8('<p:sld' + ns + '><a:blip r:embed="r3"/></p:sld>'),
    'ppt/slides/slide2.xml': strToU8(
      '<p:sld' + ns + '><a:p><a:r><a:t>按放映顺序</a:t></a:r></a:p></p:sld>',
    ),
    'ppt/slides/_rels/slide1.xml.rels': rel([['r3', '../media/pic.png']]),
    'ppt/media/pic.png': png,
  }),
)
save('资料.md', '# 资料标题\n\n测试 **加粗** ![img](https://example.invalid/image.png)')
save('小结.txt', '中文纯文本')
let doc = '%PDF-1.4\n',
  positions = [0]
function obj(data) {
  positions.push(doc.length)
  doc += positions.length - 1 + ' 0 obj\n' + data + '\nendobj\n'
}
obj('<< /Type /Catalog /Pages 2 0 R >>')
obj('<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>')
for (let n of [5, 6])
  obj(
    '<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 200 200] /Contents ' +
      n +
      ' 0 R >>',
  )
for (let color of ['1 0 0', '0 0 1']) {
  const stream = color + ' rg 0 0 200 200 re f\n'
  obj('<< /Length ' + stream.length + ' >>\nstream\n' + stream + 'endstream')
}
let pos = doc.length
doc += 'xref\n0 ' + positions.length + '\n0000000000 65535 f \n'
for (let p of positions.slice(1)) doc += String(p).padStart(10, '0') + ' 00000 n \n'
save(
  '教材.pdf',
  doc +
    'trailer\n<< /Size ' +
    positions.length +
    ' /Root 1 0 R >>\nstartxref\n' +
    pos +
    '\n%%EOF\n',
)

save('新内容.txt', '第二门课程的资料')
save('空白.txt', '')
save('旧版.ppt', 'legacy')
save('损坏.pdf', '%PDF-1.4\nmissing end')
save('伪装.docx', 'not Office')
save('超限.docx', zipSync({ 'word/document.xml': new Uint8Array(33 * 1024 * 1024) }))
