import { test } from "node:test";
import assert from "node:assert/strict";
import { generateReportBosScript } from "./reportModel.js";

test("generateReportBosScript emits valid BOS report DSL for NumberSeriesStatusReport", () => {
  const def = {
    name: "NumberSeriesStatusReport",
    source_table: "NoSeries",
    caption: "Number Series Status & Sequence Health",
    usage_category: "Administration",
    default_layout: "NumberSeriesPDF",
    processing_only: false,
    parameters: [
      {
        name: "showLines",
        caption: "Show Number Series Lines",
        data_type: "Boolean",
        default_value: "true"
      }
    ],
    data_sources: [
      {
        name: "CompanyInfo",
        source_name: "Company",
        columns: [
          { name: "company_name", source_expr: "name" }
        ]
      }
    ],
    data_items: [
      {
        name: "Series",
        source_name: "NoSeries",
        columns: [
          { name: "code", source_expr: "code", include_caption: true },
          { name: "description", source_expr: "description", include_caption: true }
        ],
        sorting: [
          { column: "code", ascending: true }
        ],
        request_filter_fields: ["code", "seriesType"],
        data_items: [
          {
            name: "Lines",
            source_name: "NoSeriesLine",
            link: "seriesCode",
            columns: [
              { name: "starting_no", source_expr: "startingNo", include_caption: true }
            ]
          }
        ]
      }
    ],
    request_page: {
      save_values: true,
      controls: [
        {
          kind: "area",
          children: [
            {
              kind: "group",
              children: [
                {
                  kind: "field",
                  name: "showLines",
                  caption: "Show Number Series Lines"
                }
              ]
            }
          ]
        }
      ]
    },
    rendering: [
      {
        name: "NumberSeriesPDF",
        layout_type: "BosLayout",
        caption: "Number Series Status (PDF)",
        bands: [
          { name: "pageHeader", band_type: "PageHeader", height: "25mm" },
          { name: "detail", band_type: "Detail", data_item: "Series", height: "8mm" },
          { name: "detail", band_type: "Detail", data_item: "Lines", height: "6mm" },
          { name: "pageFooter", band_type: "PageFooter", height: "12mm" }
        ]
      }
    ]
  };

  const script = generateReportBosScript(def);

  assert.ok(script.includes("report NumberSeriesStatusReport for NoSeries {"));
  assert.ok(script.includes('caption: "Number Series Status & Sequence Health";'));
  assert.ok(script.includes("usageCategory: Administration;"));
  assert.ok(script.includes('defaultLayout: "NumberSeriesPDF";'));
  assert.ok(script.includes("parameters {"));
  assert.ok(script.includes('showLines: Boolean [caption: "Show Number Series Lines", default: true];'));
  assert.ok(script.includes("datasource CompanyInfo from table Company {"));
  assert.ok(script.includes("column(company_name; name) {}"));
  assert.ok(script.includes("dataitem Series from table NoSeries {"));
  assert.ok(script.includes("sorting: code asc;"));
  assert.ok(script.includes("requestFilterFields: code, seriesType;"));
  assert.ok(script.includes("column(code; code) { includeCaption: true; }"));
  assert.ok(script.includes("dataitem Lines from table NoSeriesLine {"));
  assert.ok(script.includes("link: seriesCode;"));
  assert.ok(script.includes("requestpage {"));
  assert.ok(script.includes("saveValues: true;"));
  assert.ok(script.includes('field(showLines; "Show Number Series Lines") {}'));
  assert.ok(script.includes("rendering {"));
  assert.ok(script.includes("layout(NumberSeriesPDF) {"));
  assert.ok(script.includes("type: BosLayout;"));
  assert.ok(script.includes('caption: "Number Series Status (PDF)";'));
  assert.ok(script.includes("bands {"));
  assert.ok(script.includes('pageHeader(height: "25mm") {'));
  assert.ok(script.includes("label(Lbl_ReportTitle)"));
  assert.ok(script.includes('detail(dataItem: "Series", height: "8mm") {'));
  assert.ok(script.includes("textbox(Txt_Series_code)"));
  assert.ok(script.includes('detail(dataItem: "Lines", height: "6mm") {'));
  assert.ok(script.includes("textbox(Txt_Lines_starting_no)"));
  assert.ok(script.includes('pageFooter(height: "12mm") {'));
  assert.ok(script.includes("textbox(Txt_PageOf)"));
});
