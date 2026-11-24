# rtf: files where webfold and another tool differ (label before, delta >= 0.10)

| file | suite | expected | webfold | tool | tool score | driver | verdict | why |
|---|---|---|---|---|---|---|---|---|
| anydoc__tests_fixtures_rtf_text.rtf | anydoc | ref | 0.829 | striprtf | error | other tool failed | theirs wrong |  |
| generated__headings-formatting.rtf | generated | gen | 1.0 | libreoffice | 0.5 | headings | theirs wrong |  |
| generated__headings-formatting.rtf | generated | gen | 1.0 | striprtf | 0.5 | headings | theirs wrong |  |
| generated__headings-formatting.rtf | generated | gen | 1.0 | tika | 0.5 | headings | theirs wrong |  |
| generated__link-footnote.rtf | generated | gen | 1.0 | striprtf | 0.316 | links | theirs wrong |  |
| generated__list-table.rtf | generated | gen | 1.0 | libreoffice | 0.75 | items | theirs wrong |  |
| generated__list-table.rtf | generated | gen | 1.0 | pandoc | 0.708 | items | theirs wrong |  |
| generated__list-table.rtf | generated | gen | 1.0 | striprtf | 0.5 | items | theirs wrong |  |
| generated__list-table.rtf | generated | gen | 1.0 | tika | 0.75 | cells | theirs wrong |  |
| generated__nested-groups.rtf | generated | gen | 1.0 | tika | 0.769 | token_f1 | theirs wrong |  |
| generated__unicode-escapes.rtf | generated | gen | 1.0 | pandoc | 0.895 | token_f1 | theirs wrong |  |
| pandoc__test_rtf_image.rtf | pandoc | native | 0 | striprtf | error | other tool failed | theirs wrong |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | pandoc | error | other tool failed | theirs wrong |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.837 | striprtf | error | other tool failed | theirs wrong |  |
| anydoc__tests_fixtures_rtf_handmade-bin.rtf | anydoc | ref | 0.596 | striprtf | 0.127 | items | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-cocoa.rtf | anydoc | ref | 0.833 | pandoc | 0.688 | items | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-cocoa.rtf | anydoc | ref | 0.833 | striprtf | 0.5 | items | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-cocoa.rtf | anydoc | ref | 0.833 | tika | 0.5 | items | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-math.rtf | anydoc | ref | 1.0 | pandoc | 0.484 | token_f1 | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-math.rtf | anydoc | ref | 1.0 | tika | 0.455 | token_f1 | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-merge.rtf | anydoc | ref | 0.937 | pandoc | 0.471 | cells | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-merge.rtf | anydoc | ref | 0.937 | striprtf | 0.804 | cells | unreviewed |  |
| anydoc__tests_fixtures_rtf_handmade-merge.rtf | anydoc | ref | 0.937 | tika | 0.471 | cells | unreviewed |  |
| anydoc__tests_fixtures_rtf_text.rtf | anydoc | ref | 0.829 | pandoc | 0.6 | headings | unreviewed |  |
| anydoc__tests_fixtures_rtf_text.rtf | anydoc | ref | 0.829 | tika | 0.572 | headings | unreviewed |  |
| docling__tests_data_rtf_sources_legacy_sample.rtf | docling | doclingmd | 1.0 | striprtf | 0.5 | cells | unreviewed |  |
| docling__tests_data_rtf_sources_legacy_sample.rtf | docling | doclingmd | 1.0 | tika | 0.5 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_layout_data_forcepoint75-1.rtf | libreoffice-core | ref | 0.483 | pandoc | 0.281 | token_f1 | unreviewed |  |
| libreoffice-core__sw_qa_extras_layout_data_forcepoint75-1.rtf | libreoffice-core | ref | 0.483 | striprtf | 0.335 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_odfexport_data_footnote_spacing_hanging_para.rtf | libreoffice-core | ref | 0.981 | striprtf | 0.067 | notes | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_fdo48033.rtf | libreoffice-core | ref | 0.75 | striprtf | 0.5 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_fdo48033.rtf | libreoffice-core | ref | 0.75 | tika | 0.2 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_itapintblcell.rtf | libreoffice-core | ref | 0.812 | pandoc | 0.5 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_itapintblcell.rtf | libreoffice-core | ref | 0.812 | striprtf | 0.5 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_itapintblcell.rtf | libreoffice-core | ref | 0.812 | tika | 0.5 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf104085.rtf | libreoffice-core | ref | 1.0 | pandoc | 0.5 | items | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf104085.rtf | libreoffice-core | ref | 1.0 | striprtf | 0.5 | items | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf104085.rtf | libreoffice-core | ref | 1.0 | tika | 0.5 | items | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf107480.rtf | libreoffice-core | ref | 1.0 | pandoc | 0.5 | headings | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf107480.rtf | libreoffice-core | ref | 1.0 | striprtf | 0.5 | headings | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf107480.rtf | libreoffice-core | ref | 1.0 | tika | 0.5 | headings | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf153613_anchoredAfterPgBreak4.rtf | libreoffice-core | ref | 0.5 | tika | 0.25 | token_f1 | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfexport_data_tdf153613_inlineAfterPgBreak.rtf | libreoffice-core | ref | 0.5 | tika | 0.2 | token_f1 | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfimport_data_165717.rtf | libreoffice-core | ref | 0.95 | striprtf | 0.45 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfimport_data_165717.rtf | libreoffice-core | ref | 0.95 | tika | 0.435 | cells | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfimport_data_n823655.rtf | libreoffice-core | ref | 0.5 | tika | 0.0 | token_f1 | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfimport_data_sbkeven.rtf | libreoffice-core | ref | 1.0 | pandoc | 0.4 | token_f1 | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfimport_data_sbkeven.rtf | libreoffice-core | ref | 1.0 | tika | 0.4 | token_f1 | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfimport_data_tdf122430.rtf | libreoffice-core | ref | 0.5 | tika | 0.786 | token_f1 | unreviewed |  |
| libreoffice-core__sw_qa_extras_rtfimport_data_tdf78506.rtf | libreoffice-core | ref | 1.0 | striprtf | 0.5 | items | unreviewed |  |
| pandoc__test_rtf_footnote.rtf | pandoc | native | 1.0 | striprtf | 0.396 | notes | unreviewed |  |
| pandoc__test_rtf_formatting.rtf | pandoc | native | 1.0 | libreoffice | 0.837 | token_f1 | unreviewed |  |
| pandoc__test_rtf_heading.rtf | pandoc | native | 1.0 | striprtf | 0.5 | headings | unreviewed |  |
| pandoc__test_rtf_heading.rtf | pandoc | native | 1.0 | tika | 0.5 | headings | unreviewed |  |
| pandoc__test_rtf_image.rtf | pandoc | native | 0.0 | libreoffice | 0.5 | images | unreviewed |  |
| pandoc__test_rtf_list_complex.rtf | pandoc | native | 1.0 | striprtf | 0.626 | items | unreviewed |  |
| pandoc__test_rtf_list_complex.rtf | pandoc | native | 1.0 | tika | 0.864 | items | unreviewed |  |
| pandoc__test_rtf_list_legacy.rtf | pandoc | native | 1.0 | libreoffice | 0.5 | items | unreviewed |  |
| pandoc__test_rtf_list_legacy.rtf | pandoc | native | 1.0 | pandoc | 0.462 | items | unreviewed |  |
| pandoc__test_rtf_list_legacy.rtf | pandoc | native | 1.0 | striprtf | 0.5 | items | unreviewed |  |
| pandoc__test_rtf_list_legacy.rtf | pandoc | native | 1.0 | tika | 0.462 | items | unreviewed |  |
| pandoc__test_rtf_list_multiparagraph.rtf | pandoc | native | 0.4 | libreoffice | 0.9 | items | unreviewed |  |
| pandoc__test_rtf_list_multiparagraph.rtf | pandoc | native | 0.4 | pandoc | 0.9 | items | unreviewed |  |
| pandoc__test_rtf_list_multiparagraph.rtf | pandoc | native | 0.4 | tika | 0.9 | items | unreviewed |  |
| pandoc__test_rtf_list_simple.rtf | pandoc | native | 1.0 | striprtf | 0.5 | items | unreviewed |  |
| pandoc__test_rtf_list_simple.rtf | pandoc | native | 1.0 | tika | 0.5 | items | unreviewed |  |
| pandoc__test_rtf_table_error_codes.rtf | pandoc | native | 0.833 | striprtf | 0.667 | cells | unreviewed |  |
| pandoc__test_rtf_table_error_codes.rtf | pandoc | native | 0.833 | tika | 0.333 | cells | unreviewed |  |
| pandoc__test_rtf_table_nested.rtf | pandoc | native | 0.317 | libreoffice | 0.679 | cells | unreviewed |  |
| pandoc__test_rtf_table_nested.rtf | pandoc | native | 0.317 | pandoc | 0.143 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | tika | 0.533 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | pandoc | 0.25 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.0 | pandoc | 1.0 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.0 | tika | 1.0 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.803 | pandoc | 0.009 | cells | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.803 | striprtf | 0.648 | cells | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.803 | tika | 0.5 | cells | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | pandoc | 0.693 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | tika | 0.812 | items | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.5 | pandoc | 1.0 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.5 | striprtf | 1.0 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.5 | tika | 1.0 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.599 | striprtf | 0.494 | cells | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.599 | tika | 0.493 | cells | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | pandoc | 0.75 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 0.837 | tika | 0.678 | cells | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | pandoc | 0.885 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | striprtf | 0.5 | headings | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | tika | 0.5 | headings | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | pandoc | 0.794 | token_f1 | unreviewed |  |
| tika__tika-parsers-standard_tika-parsers-standard-modules_tika-parser-microsoft-module_src | tika | ref | 1.0 | pandoc | 0.776 | token_f1 | unreviewed |  |
| tika__tika-server-standard_src_test_resources_test-documents_testRTF_npeFromWMFInTikaServe | tika | ref | 0.429 | striprtf | 0.857 | token_f1 | unreviewed |  |
| unstructured__example-docs_fake-doc.rtf | unstructured | ref | 0.75 | striprtf | 0.5 | cells | unreviewed |  |
| unstructured__example-docs_fake-doc.rtf | unstructured | ref | 0.75 | tika | 0.5 | cells | unreviewed |  |
| unstructured__example-docs_language-docs_eng_spa_mult.rtf | unstructured | ref | 1.0 | tika | 0.698 | token_f1 | unreviewed |  |
