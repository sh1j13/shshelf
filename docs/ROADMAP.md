# 路线图

对齐设计文档 §15 的里程碑与计划文档 §九 的版本，二者合并如下。

| 里程碑 | Sprint | 版本 | 内容 | 状态 |
|---|---|---|---|---|
| M0 | 01–03 | v0.2.0 | 审计、统一资产模型、工作空间与存储 | ✅ 完成 |
| M1 | 04–06 | v0.3.0 | Scripts / Commands / Environment / Aliases 管理 | 未开始 |
| M2 | 07–09 | v0.4.0 | 统一搜索、执行引擎、Profiles 与 Shell 集成 | 未开始 |
| M3 | 10–11 | v0.5.0 | Docker Compose 托管与操作 | 未开始 |
| M4 | 12–14 | v0.6.0 | 健康检查、备份恢复、TUI 完善 | 未开始 |
| — | 15 | v0.9.0 | 全面测试与问题修复（Beta） | 未开始 |
| — | 16 | v1.0.0 | 正式发布 | 未开始 |

---

## M0 基础架构

- [x] 盘点现有代码（`docs/AUDIT.md`）
- [x] 建立文档体系（`docs/`）
- [x] 设计统一 Asset 模型（Sprint 02）
- [x] 定义 AssetType / AssetData / AssetStatus（Sprint 02）
- [x] 建立 Global Workspace（Sprint 03）
- [x] 建立 Storage 与 Repository（Sprint 03）
- [x] 增加 Schema Version 与迁移（Sprint 03）
- [x] 旧版数据迁移机制（Sprint 03）
- [ ] 托管文件导入能力（Sprint 04）
- [ ] 工作空间数据实际承载资产列表（Sprint 04–07：当前 assets.json 已就绪，
      扫描结果仍在内存中由 `Entry` 表示）

与设计的偏差：数据目录不是 XDG，而是项目同级 `shshelf-workspace/`（维护者决定）；
`Guard` 改为多根（方案 A）。配置/缓存目录暂未实现。

验收：能在新工作空间创建并保存资产，重启后恢复 —— 元数据已持久化；
资产列表本身仍靠扫描重建，Sprint 04 起写入 assets.json。

## M1 核心资产管理

- [ ] Scripts CRUD（Sprint 04）
- [ ] Commands Discovery（Sprint 05）
- [ ] Environment CRUD（Sprint 06）
- [ ] Aliases CRUD（Sprint 06）
- [ ] Compose 项目导入基础能力（Sprint 10）
- [ ] 统一列表与搜索（Sprint 07）
- [ ] 标签、分类、收藏（已有基础，Sprint 07 统一）
- [ ] 资产详情面板（Sprint 07）

验收：五类资产在同一工作台中展示和搜索。

## M2 执行与环境

- [ ] Script / Command Execution（Script 已有，Command 见 Sprint 08）
- [ ] 参数管理、工作目录、环境变量注入（Sprint 08）
- [ ] 执行历史（Sprint 08）
- [ ] Profile 管理与导出（已有基础，Sprint 09 完善）
- [ ] Bash / Zsh 集成（Sprint 09）
- [ ] Alias 加载（Sprint 09）

验收：能搜索资产、配置环境并完成执行。

## M3 Compose

- [ ] 项目导入与详情、服务列表（Sprint 10）
- [ ] 启动 / 停止 / 重启 / 状态 / 日志（Sprint 11）
- [ ] 配置检查（Sprint 11）

验收：可完成常用 Compose 操作。

## M4 完善与发布

- [ ] 统一健康检查（Sprint 12）
- [ ] 备份与恢复（Sprint 13）
- [ ] 错误处理与日志（Sprint 12–14）
- [ ] 性能与 TUI 体验（Sprint 14）
- [ ] 首次启动引导（Sprint 14）
- [ ] 文档完善（Sprint 16）
- [ ] Linux 发布包（Sprint 16）

---

## V1.0 验收标准映射

| 编号 | 内容 | 当前 |
|---|---|---|
| AC-01 | 创建全局工作空间 | ❌ Sprint 03 |
| AC-02 | 托管个人脚本 | ⚠️ 仅新建/扫描，无导入 Sprint 04 |
| AC-03 | 索引 PATH 命令 | ✅ |
| AC-04 | 管理环境变量 | ✅ 条目级 + profile |
| AC-05 | 管理 Alias | ⚠️ 仅只读展示 Sprint 06 |
| AC-06 | 管理 Compose 项目 | ❌ Sprint 10–11 |
| AC-07 | 统一搜索五类资产 | ⚠️ 现有搜索覆盖文件与 rc Sprint 07 |
| AC-08 | 统一标签与收藏 | ✅ |
| AC-09 | 执行脚本和命令 | ✅ |
| AC-10 | 管理 Profile | ✅ |
| AC-11 | 查看运行历史 | ⚠️ 仅最近一次 Sprint 08 |
| AC-12 | Compose 常用操作 | ❌ Sprint 11 |
| AC-13 | 基础健康检查 | ✅ 脚本级 |
| AC-14 | 备份与恢复 | ❌ Sprint 13 |
| AC-15 | 迁移旧版数据 | ❌ Sprint 03 |
