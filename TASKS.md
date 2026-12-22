# TASKS — 当前快照（2026-12-23 ★★★ selfreqpair fidelity 突破——变体矩阵 6 PASS）

## 本日战果（12-23 selfreqpair 窗口——全推送 master 绿）
- **alpha 逐字 PASS**——nb 序列与 upstream 地面真相一致（14/16）——selfreqpair 移植直证
- **qzs_ar_off 全四项逐字 PASS**——freq3 归零——upstream 脚本原样
- **regularly PASS**——REGULARLY=600 周期重置移植
- **base 车道 RMS 0.0663**（改善）·fixed 3515 守恒——selfreqpair 非但无损且向上游收敛
- **selfreqpair 机制移植**：GPS/QZS 默认 L1+L2·GAL slot0+2——频率对可配置化（GPS_FREQ/QZS_FREQ）
- vrs beta=10 双判据 PASS——Gauss-Markov 衰减 fidelity 对齐
- TCONST=10 终审否决（对照实证）——默认 100·decay 实现差配在案

## 深水区台账
- **binex 输入链**：同数据双链差 0.182（upstream 1mm 同一）——常值平移指纹——SNR 舍入混沌放大嫌疑——测量值/时间戳/GLONASS 已平反
- **sf 单频**：17.8m 垂直系统差——TCONST 假说终亡——独立机理
- **f9p 垂直**：+25cm 族——iono 状态移植经验可迁移

## 续战锚点（12-23 收官——新会话入口）
- 变体矩阵：6/9 PASS——残余 sf 深水区·bnx（引擎层在案）·l1cl5 稳态 0.108/收敛瞬态
- 022 缺 18 历元系数据边界噪音（15:59:42-59 先于数据起点——上游参考生成窗口差——environmental 结案）
- 下一高价值：收敛瞬态跨引擎公共病·rtkrcv/ssr2obs 大票
- vrs 变体矩阵侦察结案：rtk 引擎 NFREQ=2 硬编——频率对选择系**生成侧**语义（ssr2obs 决定合成信号）——消费侧变体系深架构前提非配管小票
- 方法学资产：upstream 直跑地面真相+stat 频率对照+混沌放大族识别（常值偏移=整形差·非测量错）

## 队列（价值序）
1. 022 l1cl5 全小时终审（在跑——2025 数据集首个变体）
2. vrs 变体矩阵（qzs_l1l5/gps_l1l5——rtk 引擎频率对配置）
3. binex SNR 舍入链精读
4. rtksvr/stream 子系统（~100 测试——最大剩余面）
5. ssr2obs 生成侧移植（规格在 NFREQ3_PLAN.md）

## 历史战役总账（归档）
## 战役总账（upstream 判据终审）
- **239Q：双 PASS**——abs 4.58/7.37cm（tol 9）·rel skip-90 0.096（tol 0.10）
- **st12：双 PASS**——abs 4.57/8.67cm（tol 12）·rel skip-90 0.107（tol 0.15）
- **vrs RTK 车道：upstream 级复现达成（12-23 决战收官）**——skip-90 RMS **0.048**·fix rate delta **-0.11%**·fixed **3575/3580（99.9%）**·TTFF **epoch 1**（upstream 5）·3D Max 21.5cm
  - 决胜四连：per-constellation 配对（v1 跨系统混对 ISB 污染定罪）+逐星电离层状态移植+std[1]=0.01+**resamb 返回语义定罪**（DD 对数 vs 布尔——PAR 覆盖首通之 bug）
- 157U：三赢 upstream·022Q 主判据 PASS

## 变体矩阵进展（2026-12-23 窗口——COVERAGE.md 全档）
- **30s：PASS**——TSTEP=30 复现 116/120 fixed（upstream gate ≥100）——filter2_ 协方差语义验证
- **alpha：机制级 PASS**——ALPHAAR 移植+row0 阈值逐位精确（nb17→4.92/nb20→4.29=QF[0]）；nb=14 精确串系 upstream 配对计数特异（NFREQ3 差异在案）
- **.stat 输出落地**——$SAT 记录+check_vrs_qzs_freq.py 端到端兼容验证——qzs_ar_off/vrs 频率族解锁
- **snrmask 复现链就位**——SNRMIN 全频率 testsnr 语义+nsat 列+TE 窗口门——测量在跑
- sf：NF=1 测量在跑——深水区档案对照

## 队列（价值序）
1. rtksvr/stream 子系统（~100 测试——最大剩余面）
2. claslib 变体矩阵（sf/alpha/snrmask/30s/2ch）
3. vrs 残余精化：fix 率 94→98%（ratio 边际族）·TTFF 60s vs upstream 5s·eclipse/RAIM 移植
4. f9p 垂直深水区（+25cm 族——iono 状态移植经验可迁移）
5. NFREQ3 语义前提（per-frequency 噪声建模）→ 三频车道
6. cssr2osr/ssr2rtcm 生成侧移植

## 数据资产纪律
- /tmp 重启即清——输入数据 ~/.cache/mrtk-rs-data/ 持久——pos 产出即收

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
