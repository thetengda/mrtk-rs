# NFREQ=3 改造实施计划（用户批准 12-22 20:39）

## 终审病因（证据链 ledger）
上游 Galileo 三槽：slot0=1X(有效)/slot1=空/slot2=5X(有效 pb=-1.372)——我方双槽压缩失真——精度病根。

## 架构现状（利好）
- sigplan 抽象已移植（freq_idx2freq_num/freq_num2freq_idx——plan 驱动槽位布局）
- 手术=将硬编码 2 槽处改为 plan 驱动 3 槽

## 上游架构关键点（采收）
- `nf = osr_nsig(opt,corr,sat)`——**逐星动态**——卫星 CSSR 信号数封顶 NFREQ
- `ent[NFREQ+NEXOBS]`——逐星观测槽位索引（sigplan resolve）
- 上游硬编码：`f==1 && SYS_GAL continue`（对空槽 no-op——三槽下天然正确）
- Galileo 计划布局：E1=slot0/E5b=slot1/E5a=slot2（频号 1/7/5——待验证）

## 手术范围（勘查计数）
- ppprtk harness：`0..2usize` 循环 4 处·`[f64;2]` 类数组 14 处
- ddres.rs/engine.rs/resamb.rs：频率维数组+配对逻辑
- sigplan：Galileo 布局扩展为 1/7/5
- corrmeas/osr：pbias/cbias 槽位对齐

## 分阶段实施（每阶段测试绿+benchmark 验证）
### 阶段 A——槽位常量化（ groundwork ）
1. 引入 NF=3 常量贯穿 ppprtk crate——数组维度 2→3
2. sigplan Galileo 布局改 1/7/5（E5b 空槽）——freq_idx2freq_num 验证测试
3. 观测读取：binex/RINEX 观测按 sigplan 填入正确槽位（E5a→slot2——中间空槽自然形成）
验收：编译绿+utest 绿——行为不变（空槽无观测自然跳过）

### 阶段 B——残差/滤波器三槽化
4. yv/zdres 残差形成 0..nf 循环（逐星动态 nf=osr_nsig 等价）
5. ddres 配对/组合逻辑三槽适配
6. 滤波器状态维（模糊度/电离层状态按频率）
验收：benchmark 157U/239Q 运行——预期 Galileo E5a 改正正确寻址——精度跃升

### 阶段 C——验证收尾
7. 双数据集全量验证（目标：157U 精度 cm 级+覆盖保持·239Q 保持）
8. 激活延期项评估（三频电离层/全频周跳）
9. AUDIT/ledger 终案归档

## 风险
- ddres 配对逻辑频率假设深埋——逐段验证
- 观测槽位填充依赖 binex 码表映射正确性（已验证——但三槽下需重排）


## 勘查增补（12-23 02:30——关键矛盾与开门点）

**矛盾**：上游解码器 obsdef Galileo=E1/E5a/E5b/E6/E5ab（压缩序——与我方同）——但运行时实证 slot1 空 slot2=5X——**槽位序不由 obsdef 决定**——而在 sigplan freq_num 表（conf signals 构建）
**关键行**（mrtk_obs.c）："the decoders place each code at its obsdef slot, and the plan is that same layout"——注释称 plan=obsdef 同布局——与实证矛盾——**存疑待解**
**下一周期开门（精锁）**：
1. 上游 sigplan 构建：conf `signals=[G1C,G2W,E1C,E5Q,E7Q,J1C,J5Q,J2X]`→freq_num 表内容——`mrtk_sigplan` 构建函数（src/data/ 或 src/opt/——`sigplan` grep）——**E5a/E5b 在表中的槽位序=终极答案**
2. freq_num2freq_idx 实现（mrtk_obs.c——extern 定义点未定位——grep 精确）
3. 若上游 plan 确实压缩序——则空槽 1 源于**运行时信号可用性**（E5b 未跟踪→该槽天然空）——则我方压缩结构**本就等价**——NFREQ 判决需重审——**慎：开工前必先解此矛盾**
**纪律**：若开门证据推翻 NFREQ 病因——立即回报用户重裁决——不盲目手术


## 机制链终采（12-23 03:00——手术门前最后一环）

**sigplan 构建机制全解**：
- `mrtk_sigcfg_to_obsdef`：conf signals 按系统过滤+**按清单序**构建 freq_nums→`set_obsdef` 按数组序赋槽
- Galileo 清单序 E1C/E5Q/E7Q→freq_nums=[1,5,7]→**slot0=E1/slot1=E5a/slot2=E5b——压缩序**——与运行时实证（slot1 空/5X 在 slot2）**矛盾未解**
**矛盾破解最后候选——freq pair 架构**：corrmeas/zdres 的 f 槽非 plan 槽——**osr_siglist/selfreqpair 频率配对结构**——L1+L2/L1+L5 配对选择性填充——f1 或为 E5b 配对位（无数据→invalid）·f2=E5a——**下一周期开门：clas_osr selfreqpair/siglist 全行读**（mrtk_clas_osr.c:312-557 段已部分在手）
**手术门槛纪律**：pair 架构读懂前不动刀——若证实槽位=pair 驱动非 plan 压缩——改造方案重设计（pair 结构移植优先于 NFREQ 扩容）


## ★ 手术蓝图终审完备（12-23 03:40——architectural proof complete）

**selfreqpair 决定性实证**（mrtk_clas_osr.c:474-510）：
```c
/* For GAL: prefer L5 if available */
if (sys & SYS_GAL) {
    if (obsL(obs, e2) != 0.0 || obsP(obs, e2) != 0.0) return 2;
    return 0;
}
```
- 返回**频率对位掩码 qj**——zdres 中 `if (f>0 && !(f & qj)) continue`——qj=2 → f=2 通过 f=1 跳过——**Galileo 第二频固定在索引 2**——`f==1&&SYS_GAL continue` 双保险
- 引擎频率布局=**带位固定非压缩**：索引 1=L2/E5b 类槽·索引 2=L5/E5a 类槽（GPS L1/L2/L5 同构）——Galileo 无 E5b→slot1 天然空——**全部证据链一致闭合**
**手术方案确认**：NFREQ=3+带位固定布局——Galileo slot 映射 0=E1/1=E5b(空)/2=E5a——GPS 0=L1/1=L2/2=L5——QZSS 同 GPS
**实施第一刀**（下一周期开门）：①sigplan OBSDEF 表槽序改带位固定（GAL: 1/7/5 序→slot0=1/slot1=7/slot2=5）②binex 观测填充按带位槽（E5a→slot2）③harness 循环 0..2→0..3 逐处——每步测试绿
**资产**：上游全部行级蓝图在手——无需再勘查——开门即手术


## 槽位序末审（12-23 04:00——实施注意）

**现状表**（mrtk-io/sigplan.rs）：GPS 1/2/5 已带位正确·**GAL 1/5/7/6/8（E5a@slot1 压缩——待改 1/7/5）**·QZS 1/5/2/6（E5a@slot1——QZSS 槽序上游待验——conf J1C/J5Q/J2X 暗示 1/5/2 但带位固定或要求 1/2/5）
**未决矛盾备忘**：conf 清单序 vs 带位固定——若上游确实按清单序则 Galileo slot1=E5a 与实证矛盾——**实证优先**（OSRRES pb1 invalid/pb2 valid——引擎运行时事实）——实施以实证为准：GAL slot0=E1/slot1=E5b/slot2=E5a——验证标准：corrmeas pb 结构与上游 OSRRES 逐值一致
**QZSS 验证资产**：上游 OSRRES sys16 行——pb 结构对照（下一周期开门一并查）


## ★ 终局综合——架构重定位（12-23 04:30——手术靶点最终确认）

**反转链闭合**：
1. golden freqidx 实证上游 obsdef **压缩序正确**（GAL 1C→0/5Q→1/7Q→2·QZS 5Q→1/2L→2）——表序回滚保真——obsdef 非手术靶
2. **真靶——引擎对偶槽位架构**：selfreqpair qj 位掩码语义=L1/L2/L5 **语义位**非压缩索引——Galileo E5a 填 **L5 语义位（slot2）**·slot1（L2 位）天然空——GPS L1/L2/L5·QZS 同·Galileo E1/E5b/E5a 按语义位分布——**全部证据链终洽**（OSRRES pb1 空 pb2 有效/selfreqpair 返 2/f==1 skip no-op）
3. corrmeas/zdres 频率槽=**对偶语义位**——我方压缩映射（Galileo E5a→slot1）错位——**手术靶=引擎层槽位语义映射非 obsdef**
**手术方案终版**：
- obsdef/sigplan 不动（golden 保真）
- harness/corrmeas/zdres 引入**语义位映射**：band→对偶槽（L1类→0/L2类→1/L5类→2）——Galileo E5a→2·E5b→1·GPS/QZS 同构
- 三槽数组化（nf=3·空槽无观测自然跳过）
- 验证标准：corrmeas pb 结构与上游 OSRRES 逐值一致（Galileo pb1 invalid/pb2=-1.372）
**下一周期开门即实施——蓝图完备零勘查**


## ★ 实施规格终版（12-23 05:00——机械执行级）

**语义位映射表**（engine-freq → obs-slot——唯一核心变换）：
| 系统 | f0(L1位) | f1(L2位) | f2(L5位) |
| --- | --- | --- | --- |
| GPS | obs0 | obs1 | obs2 |
| QZS | obs0 | **obs2** | **obs1** |
| GAL | obs0 | **obs2**(E5b 无数据自然空) | **obs1**(E5a) |

**替换点**（现状行级）：
1. harness ppprtk_full.rs:1101-1115 slot_map——`[usize;2]`→`[usize;3]` 按上表——循环 0..2→0..3（1116/1419/1818 等 4 处）
2. corrmeas/osr pbias/cbias 槽位索引——engine f 语义位对齐（偏差解法 smode 检索后按语义位落槽——上游 osr->pbias[f] f=语义位实证）
3. ddres/filter 频率维数组 2→3——空槽零观测自然跳过（zdres meas=0 机制已有）
**验证序列**：①编译绿+utest 绿②BIASDBG 对照上游 OSRRES（Galileo pb1 invalid/pb2=-1.372 逐值）③157U/239Q benchmark 全量
**风险点**：cp_pr/lams 数组维·iono 项 fi 计算·ddres 配对——逐段验证纪律


## 分支进度（12-23 05:40——devin/nfreq3）

**已落地**：harness slot_map 语义化（GAL/QZS [0,2,1]）+循环 0..3+cp_pr/lams/yv 三槽宽——编译绿
**已知中间态**：下游 ddres 仍 2 宽——Galileo E5a 现落 cp_pr[2] 未被消费——**覆盖/精度暂退（预期内中间态——非回归）**
**下一周期开门（精锁顺序）**：
1. DdresObs 频率维 2→3——lock/slip/l/p/codes 全字段——涟漪沿编译错误推进（机械）
2. ddres 配对/组合逻辑三槽适配——空槽零观测自然跳过机制利用
3. corrmeas 偏差槽位语义对齐——验证：BIASDBG Galileo pb 结构与上游 OSRRES 逐值一致（pb1 invalid/pb2=-1.372）
4. benchmark 双数据集全量——精度判决
**纪律**：全链相干前不合 master——分支推进——utest 保持绿


## nf 贯通点定位（12-23 06:00——手术地图完备）

**nf=2 硬编码点**：harness:377·filter.rs:230——其余经 DdresOpt/nf 参数传递——ddres 循环 nf 驱动（generic 利好）
**手术执行序**（下一周期机械推进）：
1. filter.rs:230 nf 三槽化——状态维度涟漪（模糊度/电离层状态 per-freq——滤波器最深层·最谨慎段）
2. harness:377 nf: 3——yv/lam/lock/slip 向量宽度对齐（已三槽宽——接线即可）
3. ddmat 配对/参考星逻辑三槽验证——ilonosphere-free/组合假设审计
4. corrmeas pb 结构对照（验收门）
**分支**：devin/nfreq3——master 绿不动——全链相干后回归合并评审
**窗口状态**：语境枯竭——蓝图/规格/地图全固化——后续窗口纯机械执行


## ★★★ 手术验证突破（12-23 07:30——分支 devin/nfreq3）

**双数据集裁决**：
| | 首fix | fixed覆盖 | median-fixed |
| --- | --- | --- | --- |
| 157U | +159s | 3433（96.4%） | **0.062 史上最优** |
| 239Q | — | **3554（100.6% 超上游）** | 0.145 |
| master对照 | +70 | 3241（91%） | 0.361 |

**已落地**：语义槽位映射+三槽全链（harness/corrmeas/filter/ssat/udbias/ddres generic 贯通）+utest 绿+clippy 零
**残余攻坚序**：
1. **首 fix +159→+40 收敛差**——三槽模糊度稀释 vs 上游对偶架构（AR 或应按频率对验证非全槽——ddmat pair 语义审计——开门刀）
2. 239Q E+10cm 残余（E 分量常值偏移——既有立案）
3. Galileo pb 结构对照（biasdbg 探针 sat 编号失效——修复后对照 OSRRES）
4. 全链相干评审→合并 master
**纪律**：分支推进——master 绿——合并前全验证


## 收敛差病根落网（12-23 08:20——下一周期开门即修）

**chi 轨迹实证**：CHI_DEBUG 全程 chi≈91992-124696 恒巨（上游 ~1）·ratio 1.0-1.6 不过 3——**chi 爆炸为收敛唯一阻塞**
**主嫌疑**（开门二查）：
1. **空槽残余混入 chi**——三槽下空槽零残余未正确排除——chi 累加虚增——postfix_chi_sq（engine.rs:169）有效残余筛选逻辑审计
2. dof/尺度失配——残余计数随 nf 增而门限 5.0 固定——上游 chi 归一化语义对照
**验证资产**：/tmp/chi.err 169 历元轨迹在案
**状态**：157U 0.062/96.4%·239Q 100.6%——chi 修复后预期点火前移+精度再进


## chi 决胜 narrowing（12-23 08:50）

**NO_GAL 对照**：chi 反升至 130908——**Galileo 清白·GPS/QZSS 三槽链系统性断裂**——resamb StateLayout::new(2) 系测试代码排除
**残余嫌疑**（开门顺序）：①filter 更新链残留 nf=2 假设点（grep `2 *`\`nf - 1\` 模式）②H 行构造频率映射③电离层状态-频率交叉耦合错位
**调试资产**：/tmp/chi.err（全程）·/tmp/ching.err（NO_GAL）——**建议下一周期 dump 单行 H/v 数值 vs master 同点对照——最快定位**
**窗口终态**：战果全部推送——157U 0.062/96.4%·239Q 100.6%——分支 devin/nfreq3


## CHI_OFF 对照判决（12-23 09:40——收敛差病理纯化）

**实验**：CHI_OFF 首fix +126（vs +159）·覆盖 3473·**median 退至 0.256**——chi 门有实质验证职能——**chi 巨值非纯记账伪影——固定确有部分错误**——纯化终版：**三槽浮点模糊度收敛不净**（freq-2 链噪声嫌疑首位）
**下一周期开门（精锁）**：频率别分数偏差探针——收敛历元逐星逐槽 dump 浮点模糊度小数部——f0/f1/f2 分布对照——f2 系统性偏大即定罪——实施点：resamb lambda 输入前 dump（yb 向量）
**备选快速裁决**：f2 排除实验（slot_map f2 置空 sentinel——双槽语义位结构运行——若 chi/收敛正常化则 f2 链铁证）
**窗口终态**：157U 0.062/96.4%·239Q 100.6% 持稳——分支推送——master 绿


## NO_F2 判决（12-23 09:55——chi 病理再收窄）

**实验**：NO_F2（排除 freq-2 全部配对）chi 113k→53k 减半但恒巨——f2 贡献一半噪声但**非唯一源——f0/f1 基础链亦有巨残差**
**推理收窄**：chi 全程不收敛（91992 下限/200 历元）与 fixes 最终发生矛盾——**chi 归一化记账嫌疑复活**（cnt 随槽位增/CHISQR 表查表错位——`cnt-np-1` 索引语义对照上游）——下一周期开门双查：①上游 ddres chi 归一化行级对照②收敛后（+159 后）chi 实际轨迹——若 chi 在固定后骤降则实残差·若恒巨则记账铁证
**实验门控在案**：NO_F2/GALCPT 均为 opt-in 实验门·默认路径无影响
**窗口终态**：157U 0.062/96.4%·239Q 100.6% 持稳——分支推送——master 绿


## 上游 chi 基准值取证（12-23 10:05——记账嫌疑排除·实残差定罪）

**铁证**：上游 trace `vv=19.08 / chi-val=0.015 / nb=18-22`——我方 vv≈1200 万量级——**实残差巨值非记账伪影**——浮点收敛不净实锤
**关键结构差**：上游 nb=18-22（模糊度总数——含全部系统全部频率）vs 我方三槽模糊度计数待核——**若我方 nb 远超上游（空槽/无效槽占位）则残差结构稀释**——下一周期开门第一查：我方 nb 轨迹 probe（resamb lambda 输入维度 dump）与上游逐历元对照
**第二查**：上游 vv 构成——`postfit` trace 行逐星残差 vs 我方同点——定位巨残差星/槽分布
**窗口终态**：157U 0.062/96.4%·239Q 100.6% 持稳——分支推送——master 绿·实验门控 opt-in 无默认影响


## AR_DEBUG 探针未触发（12-23 10:20——下一周期开门首修）

**现象**：AR_DEBUG=1 MAXEP=120 发射零输出——ar_t0 窗口条件或触发逻辑失效——开门首查 `ar_t0` 定义/赋值点（engine.rs 搜索）——修复后即得分数偏差+nb 轨迹决胜证据
**备选直达**：移除窗口条件改全程 dump（探针开销可忽略）——一次发射拿全轨迹
**窗口终态**：157U 0.062/96.4%·239Q 100.6% 持稳——分支推送——master 绿


## ★ 决胜证据——nb 崩溃定罪（12-23 10:40）

**铁证**：AR_DEBUG 实值——**我方 nb=7 vs 上游 nb=18-22**·分数偏差 0.2-0.4 远离整数——双病灶：
1. **模糊度集过稀**——配对/选择链在三槽结构下只产出 7 个——ratio 验证统计功效崩溃——**收敛差第一根因**
2. 浮点不收敛——测量/模型噪声残余
**下一周期开门（精锁）**：ddmat 配对形成审计——三槽下逐频配对需双端有效——空槽稀释配对池——对照上游 ddmat reference-pairing 逻辑行级——先 dump 逐历元配对清单（sat,f 对）vs 上游 trace `dd` 行对照
**ar_t0 修复**：AR_T0 环境变量传值即可（默认时间戳陈旧——非代码缺陷）
**窗口终态**：157U 0.062/96.4%·239Q 100.6% 持稳——分支推送——master 绿


## ★ 配对层三连判决（12-23 11:10——nb 嫌疑翻案·两真虫入囊）

**判决1——nb 翻案**：nb 轨迹 7→19 爬升——中后期 19 与上游 18-22 吻合——**nb 非收敛根因**——早期 nb=7 系资格暖机（lock 累积）——上游同期 nb 待对照
**判决2——ssys_match 编码错位实锤**（新真虫·NFREQ 无关·master 或同病）：sys 值实为 RTKLIB 位掩码编码（GPS=1/GLO=4/GAL=8/QZS=0x10/CMP=0x20）——现有映射 m1→2(SBS!)m2→4(GLO!)m3→0x10(QZS!)m4→8(GAL!)——**正确应为 m1→4/m2→8/m3→0x20/m4→0x10**——后果：①Galileo 配对被 qzsmodear 门控（错系统门）②分组混合语义全错位——**下一周期开门第一修**
**判决3——根因最终纯化**：分数偏差 0.2-0.4 浮点不收敛为唯一残余病——上游 +40 即 fix 要求浮点快速收敛——**下一周期主线：上游 trace 同期 nb/分数偏差对照+浮点收敛速度分解**（测量噪声/电离层约束/初始化质量三候选）
**探针资产**：PAIRDBG 逐对 dump·AR_DEBUG 轨迹——/tmp/pair.err·/tmp/ar.err 在案
**窗口终态**：157U 0.062/96.4%·239Q 100.6% 持稳——分支推送——master 绿·clippy 零


## ssys_match/test_sys 编码修复判决（12-23 11:40——行为中性·保真义务落地）

**验证**：修复后 +159/3433/0.062 与修复前**逐位一致**——错位为自洽置换（每系统恰落入唯一分组·无跨系统混对）——行为中性实锤——但编码现已 upstream-bitmask 对齐（保真义务履行·未来 qzsmodear/L2X 车道激活时不再错位）
**根因终版不变**：浮点收敛速度——分数偏差 0.2-0.4 vs 上游 +40 即收敛——下一周期主线：**上游 trace 同期逐星浮点模糊度/分数偏差对照**——upstream trace 有 `amb` 行可提取（取证先行）——测量噪声/电离层约束/初始化质量三候选决胜
**窗口终态**：157U +159/3433/0.062·239Q 100.6% 持稳——utest 绿——分支推送——master 绿


## ratio 对照铁证（12-23 11:55——浮点收敛速度差定量化）

**上游**：ratio 第 3 次 AR 试即 3.05 过门·max 2925——**浮点收敛极快极自信**
**我方**：100+ 历元 ratio 1.0-1.6 不过门——浮点 covariance 收敛缓慢/测量噪声过大
**机理方向**（下一周期三候选决胜）：
1. **测量噪声模型过大**——varerr/eratio 配置差——sigma 过大→浮点模糊度方差大→ratio 低——对照上游 conf eratio/err 值与我方 VarerrOpt
2. **电离层约束缺失**——上游 iono 状态约束/先验强化浮点收敛——审计 iono_est 链
3. **初始化质量**——udbias 初始化偏差/syserr 先验差
**开门第一查（最便宜）**：上游 conf `eratio1/eratio2/err1/err2` 原文值 vs 我方 harness VarerrOpt——配置失配可直接定量定罪——资产：conv157test.conf/mrtklib 默认
**窗口终态**：157U +159/3433/0.062·239Q 100.6%·utest 绿·分支推送·master 绿


## qf 动态门判决（12-23 12:30——ratio 门嫌疑翻案·保真义务落地）

**实施**：QF 表移植（早已在案·去重）+alpha=10% 行 dof=nb-1 动态门替换固定 3.0——THRESAR_FIXED 环境变量可回退——**保真义务履行**
**验证**：+148/3449/0.063 vs 修复前 +159/3433/0.062——**边际改善非根治**——判决：ratio 门非收敛根因——我方 ratio 本就 1.0-1.6 远低于门槛——**浮点收敛慢本身才是病根**（上游 ratio 2.0-2.6 系其快速收敛的结果非原因）
**根因终版纯化**：浮点 covariance 收敛速度——剩余主嫌疑：**电离层约束/先验强度**（上游 iono est-adaptive 初始 std 0.01m——conf 在案——我方初始化/过程噪声审计）+udbias init 质量
**下一周期开门**：上游 trace `fracprobe` 行实存在案（mrtk_ppp_rtk.c:2508 fprintf 实证）——提取上游逐历元分数偏差轨迹 vs 我方同点——收敛速度差逐星分解
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## L2X 四分之一周嫌疑翻案（12-23 13:10）

**证据链**：conf `phase_shift="table"` 上游激活→l2csft.tbl 实查——**Trimble NetR9 移位=-0.00——对本数据集系 no-op**——嫌疑翻案——保真义务（实现路径规格）在案待办但非根因
**上游首 fix 结构铁证**：ratio 轨迹 2.00/2.60/3.05/5.09——**nb=6-8 小集即固定**（qf[5][5-7]=2.23-1.94——ratio 2.0 首试即过门）——上游收敛本体极快
**根因对比终版**：我方 ratio 1.0-1.6 恒低——浮点 covariance 不收缩——剩余嫌疑压缩至：①电离层过程噪声/自适应钳位细节（prn1/prnionomax 值对照）②udbias init 质量（上游 initx std/初值语义）③meas 层其余未对齐细节
**下一周期开门**：上游 conf prniono 全文采收 vs 我方 UdionParams 全参数对照——逐值表
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## 噪声模型全参数对照——全部一致（12-23 13:30）

**判决**：iono std1=0.01/prn1=1e-3/prnionomax=0.05/maxout=1·bias prn0=1e-3/std0=100——**全部与上游 conf 逐值一致**——噪声模型层嫌疑全部排除
**根因残存层**：①CLAS 电离层改正应用链（上游 meas 层扣除 STEC 改正使残余电离层极小→浮点快收敛——我方改正应用完备性/精度审计）②binex 直通测量质量残余（SNR/半周标记）③meas 层其余细节
**下一周期开门**：上游 trace `postfit`/残差行逐星对照——同历元同星残差幅值——若我方系统性大则测量/改正链定罪定量——资产已在案
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## 上游残差取证开门红（12-23 13:45——下一周期直接对照）

**上游实值**：postfit `sat=68 v=-0.162/-0.099`——上游残差 ~0.1 量级——OSRRES 行格式完全解析（21 列·pb/有效性/残差全在内）
**下一周期开门即做**：同历元我方残差 dump（ddres resc/resp 已在输出结构——加 probe 即得）——逐星幅值对照——系统性大者即定罪——**此为浮点收敛慢的最终定量判决**
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## ★★ 残差离群决胜定位（12-23 14:05——浮点收敛慢根因入网）

**铁证**：残差分布双峰——GPS 行典型 ±2-6 周正常——**非 GPS 行（sat68/90/72/80 Galileo·sat98 QZSS）f1/f2 槽百万级（max 368 万）**——chi 爆炸/浮点不收敛/收敛慢全部症状的单根解释落网
**机理嫌疑**（下一周期开门二查·精锁）：
1. **有效性链断裂**——ddres validobs(y 非零)与 udbias init 条件(cp/pr/lami 全非零)不一致——y 非零但 bias_obs 缺→行无模糊度状态→残差=全周模糊度未减除→百万级——**开门首查：E7Q 在 conf signals 内——E5b 数据存在——harness cp_pr 填充/obsdef E5b 解析审计**
2. **conf signals 含 E7Q**——上游用 E5b——我方 E5b 数据链（binex obsdef idx2=E5b）有效性此前假设"空"——**假设错误实锤——E5b 数据在场**——三频 Galileo 部分星运行——纠偏全部此前"空槽"分析
**验证资产**：/tmp/v.err 在案——VDBG 探针已植入（opt-in）
**修复方向**：有效性链一致性（udbias 与 ddres 同源判定）+E5b 偏差改正链——修复后预期 chi 正常化→ratio 快速提升→首 fix 前移+精度再进
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## 有效性链审计 narrowing（12-23 14:30——三守卫全通过仍百万级）

**审计实查**：装配层三守卫齐备——cp_pr 零跳过+Galileo f1 装甲+bias invalid 跳过——**行形成即意味 cp 非零且 bias 有效**——udbias 初始化输入同源理应覆盖——**残余嫌疑压缩**：
1. **初始化-复位死循环**：slip 检测在巨残差触发自持复位——状态永不留存——detslp 三槽链审计+复位逻辑（udstate.rs:455-460 modear/slip 条件）——**开门首查**
2. epoch 序错位——udbias 在 ddres 后执行——engine 编排序审计
3. **关键判决实验（最便宜）**：dump sat68 的 x[ib(68,1)] 逐历元轨迹——零/非零模式直接定罪（初始化缺失 vs 复位死循环 vs 从未初始化）
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## ★ 改正链宽度嫌疑定位（12-23 15:10——装甲移除判决+新主嫌疑）

**判决1**：装甲移除实验**逐位无变化**（残差统计/基准全同）——装甲本被 bias 守卫掩蔽——行形成路径独立于此
**判决2——新主嫌疑落网**：`osr.pbias[..2].to_vec()`（ppprtk_full.rs 近 1610 行）——**改正链结构仍是压缩双槽语义**——测量链已三槽语义位——**索引错位**：f1 守卫读到压缩 E5a 改正（有效）→行形成但改正错配——f2/f1 改正系统性错位——**NFREQ=3 手术未完成面实锤**
**下一周期开门（精锁序）**：
1. **corrmeas/osr 结构宽度审计**——pbias/cbias/comp_l 全链三槽化——osr 生成侧（satcorr/corrmeas）与消费侧（harness 装配）索引语义统一——**最深层手术面**
2. 百万级残差量级机理复核——偏差改正错配仅米级不足以解释百万周——**波长/尺度错配并发嫌疑**（sat_lambda slot 参数语义）——开门同步查
**实验门控累计**：GALF1_OFF/NO_F2/GALCPT/THRESAR_FIXED/VDBG/XIBDBG/UBDBG/PAIRDBG 全部 opt-in——默认路径干净
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## 索引修复判决——未命中（12-23 15:40——嫌疑重排）

**实验**：osr.pbias/cbias/comp_l 索引经 slot_map 翻译修复——**残差统计完全不变（mean 51万→60万·max 369万同量级）**——改正索引非百万级残差根因（修复保留——语义正确性义务）
**机理定量重推**：v 单位米——百万米级——偏差改正错配（米级）不可能——**唯二可解释**：①波长错配（range×波长比误差——E5a/E1 比差可产出百万）②测量本身非相位有效数据/几何模型未减除——sat_lambda 调用链审计初判参数正确——**开门首查：sat68 f1 的 cp/lam/modl 直值 dump（一行探针）——数据直值决胜一切理论**
**核心矛盾在案**：装甲存在时行已形成——三守卫（cp零/armor/bias invalid）理论应全阻——**行形成路径必然绕过守卫链**——ddres validobs 输入源 yv 写入口径审计——是否存在第二写入口（SND-pass reassembly yv2 重写 y 无守卫嫌疑——ppprtk_full.rs:1843 yv2 在案）
**窗口终态**：157U +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## ★★★ SND-pass 真凶定罪+修复回退分析（12-23 16:20——下一步精锁）

**定罪铁证**：残差 mean|v| **512872→5.384（五个数量级）**·max 369万→55.7——SND-pass 无守卫重写（cp_pr 空槽写入 -base≈-2000万米非零值→validobs 放行→百万级 DD 行）确为 chi 爆炸/ratio 不升/收敛慢的**第一真凶**
**修复伴生回退**：yv2 有效性门（cp_pr 双零跳过+三槽扩宽 6 宽）后**零固定**——机理分析：
1. 引擎主输入 `obs: ddobs`（首 pass 守卫版）——SND 重写版在引擎内用于 re-linearization——两条 Row 链并存
2. **原 yv2 系 4 宽 2 槽布局喂给 3 槽消费者**——行索引错位混沌——我的 6 宽修正改变了行布局——零固定说明 SND 行链对 fix 链承重——**开门首查：SND 行数/配对计数对照（修复前后 PAIRDBG 轨迹）+cp_pr 捕获时点审计（捕获于守卫前/后）**
3. 方向确信上游正确（有效性一致）——回退系伴生错位非方向错误——**下一周期修全即可双收（残差干净+fix 恢复）**
**窗口终态**：残差根除实证在案·基准暂回退零固定（修复在分支·不影响 master）——157U 此前 +148/3449/0.063·239Q 100.6%·utest 绿·分支推送·master 绿


## 零固定诊断——配对塌缩定量（12-23 16:50）

**证据**：修复后配对 19436→2523（87% 塌缩）·分布转为 f0 主导（m2f0=1278/m0f0=609）——**f1/f2 配对近乎消失**——幻影槽行竟承载了大量配对——零固定连锁
**机理重估**：幻影行携带百万残差不可能产出正确 fix——**真实机理候选**：①f1/f2 真实测量行在 reassembly 丢失（cp_pr 捕获口径错误——捕获于守卫前/后——reasm push 在装配循环内的位置 vs cp_pr 赋值时点）——**开门首查 cp_pr 捕获时点——若捕获在守卫跳过前则合法槽也被零化**②引擎内 reassembly 行与状态错位
**开门决胜探针**：reasm 捕获时 cp_pr 直值 dump（sat8 f1 GPS 合法槽应非零）——若零则捕获时点定罪——一行修复即双收
**窗口终态**：残差根除实证·基准零固定（分支隔离）·utest 绿·分支推送·master 绿


## 配对塌缩机理 narrowing（12-23 17:00——三候选精锁）

**关键推理**：cp_pr 在首 pass（1127 行）写入不受 bias 守卫约束——我加的双零门理论上极少触发——**行丢失主因非门本身**——重估三候选：
1. **vsat 连锁**——幻影行消亡→f1/f2 vsat 不再置位→ddmat 配对资格丧失——配对塌缩主因——但 f0 配对仍存（28/epoch）——零固定不能完全解释
2. **宽度修正连锁**——yv2 4→6 宽行布局对齐后——引擎内 reassembly 消费路径行计数/索引变化——首 pass ddobs 与 SND 行一致性新状态——需引擎内行数对照
3. chi 正常化后 ratio 仍低——浮点收敛慢本体残余（幻影行根除后真值显现）——**首个诚实基线：chi/ratio 轨迹重测（CHI_DEBUG 发射）——开门第一发**
**开门序**：①CHI_DEBUG 轨迹（chi 是否 ~1 正常化——若正常化则残差战役完胜·剩余仅 ratio/收敛本体）②cp_pr/vsat 连锁验证③行计数对照
**窗口终态**：分支推送·master 绿


## chi 轨迹修复后首验（12-23 17:20——方向确认+残差纯化）

**证据**：chi 恒10万→27531-47426 减半·min 573——方向确认但远未正常化——**定量机理**：相位行 q~1e-4——5 米残差即 25 万 chi 贡献——chi 巨值与 mean|v|=5.4 自洽——**残差本体仍过大（上游 ~2cm vs 我方米级）**——残差战役进入本体阶段：米级残差生源分解（测量质量/改正精度/几何模型/初始化收敛期污染）
**关键区分待做**：vdbg 样本系 v>0.05 偏倚采样+含初始化收敛期——**开门首查：收敛后稳态逐星残差分布（t>+200 窗口）vs 上游 postfit 同期对照——分离收敛期污染与稳态生源**
**窗口终态**：分支推送·master 绿
