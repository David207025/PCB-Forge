#import "layout.typ": render_page

#let project = ("global_fields": ("betreuer": "SteK", "date": "09.09.2026", "document_status": "Prototyp", "gepr": "VacD", "gez": "VacD", "id_nr": "5AHEL", "lang": "DE", "material": "", "name": "David Vacaroiu", "revision": "1", "scale": "1:1", "share": "SteK", "subtitle": "Main PCB", "title": "Venturi", "tolerance": "", "version": "1.0"), "pages": (("content": "pcb", "extra_args": ("--black-and-white",), "layout": ("orientation": false, "size": "a4"), "local_fields": ("document_title": "Beilage", "document_type": "Layout Top", "page": "1", "pages": "1"), "path": "Venturi_MainPCB_1797956059_F.Cu_Edge.Cuts.svg", "variant": "default"),))
#let global_fields = project.global_fields
#let page_data = project.pages.at(0)

#let render(
  layout: page_data.layout,
  local_fields: page_data.local_fields,
  global_fields: global_fields,
  content: page_data.content,
  path: page_data.path,
) = {
  render_page(layout, local_fields, global_fields, content, path)
}

#render()
