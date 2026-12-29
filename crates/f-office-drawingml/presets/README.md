# Preset definitions

`presetShapeDefinitions.xml` is the file of preset shape definitions of ECMA-376 Part 1, 5th edition (ECMA-376-1:2016), unchanged: the file `presetShapeDefinitions.xml` of `OfficeOpenXML-DrawingMLGeometries.zip`, which lies in Ecma's download `ECMA-376-1_5th_edition_december_2016.zip`. Its SHA-256 is `2f7c868d857c1e3c4b5a6068759fe0e07d77ad58377a6618d1b02ba3507b6939`.

`presetTextWarpDefinitions.xml` is the file of preset text warp definitions of the same edition, unchanged: the file `presetTextWarpDefinitions.xml` of the same `OfficeOpenXML-DrawingMLGeometries.zip`. Its SHA-256 is `89640bd4aeedfa2c578d1d1acc50d569865ebdef315fd4b468087c25e36acada`.

The files are © Ecma International. Neither the download nor the files carry Ecma's notice, so [NOTICE](NOTICE) holds Ecma's default copyright notice, the copyright license and disclaimer of Ecma's text copyright policy (version 3, December 2025), verbatim; it covers the files and the tables that are made from them.

The table `src/preset/definitions.rs` is generated from `presetShapeDefinitions.xml`, and the table `src/warp/definitions.rs` from `presetTextWarpDefinitions.xml`; each carries Ecma's notice. The standard defines `upDownArrow` twice identically and has no `upArrow`. Its warp file has no definition of `textNoShape`, which warps nothing.
