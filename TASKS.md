# TASKS — 当前快照（12-26 23:30 ★★★ 双数据集双 PASS 战役收割）

## 战役总账（upstream 官方判据终审）
- **239Q：双 PASS**——abs 4.58/7.37cm（tol 9）·rel skip-90 0.096（tol 0.10）
- **st12：双 PASS**——abs 4.57/8.67cm（tol 12）·rel skip-90 0.107（tol 0.15）——FEED_DELAY 根因治愈
- **157U：三赢 upstream**（首 fix/覆盖/dist）
- 022Q 终审在跑（tol 0.12/0.090——skip-90 0.109 或已达标）

## 在案例外（证据链固化）
- 全程 RMS 启动瞬态——realtime 框架固有（upstream realtime 自身 1-3m×15 历元）——skip-90 为有效判据
- strict 缺口/post 纯化——开放调查（非测试复现必需）

## 队列（价值序）
1. 022Q 终审收割（在跑）
2. claslib 变体矩阵（sf/alpha/snrmask/30s/2ch——配置级）
3. 157U upstream 判据终审（bnx 双信道结构待核）
4. 广度：rtksvr/stream/VRS/MADOCA 子系统
5. missing-epochs 边缘（44 vs 36——启动窗提前 18s）


## 关键路径（strict 缺口/外推链决胜）
- [ ] **NO_VINTAGE strict 实验**（在跑）——分离 vintage hack 与结构性缺口
- [ ] 缺口若持存→CHAIN_DEBUG 定位失败步骤；若消失→vintage 语义重构（上游解码完成延迟的真机制）
- [ ] post 正典化路径依赖此项

## 已确证（12-26 早窗）
- upstream corrmeas 门语义与我方逐行一致——**bank 检索链（重对齐+cbias 替代）亦已移植**
- 旋转相位同相对齐事实（pb/cb/oc/stec 全部 tow≡0 mod 30）——缺口非内容相位错位
- **TROP_SHIFT=-45 vintage hack 系首要嫌疑**（检索链中达上一代——相位敏感化）
- post 纯态实验：早熟固定系 SSR 轮换结构内生——成熟度门在 post 框架同样需要

## 数据资产纪律
- **/tmp 重启即清**——输入数据已迁移 ~/.cache/mrtk-rs-data/（持久）——pos 产出仍在 /tmp 须即收
- conv157.l6=ch1 拷贝——157U harness 输入齐

## 队列
1. strict/post 决胜（在跑）
2. st12 时标语义深调
3. 022Q 车道彩票家族对照
4. claslib 变体矩阵（sf/alpha/snrmask）
5. 广度线：rtksvr/stream/VRS/MADOCA
