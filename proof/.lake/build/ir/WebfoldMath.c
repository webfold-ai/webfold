// Lean compiler output
// Module: WebfoldMath
// Imports: public import Init public meta import Init public import Aeneas
#include <lean/lean.h>
#if defined(__clang__)
#pragma clang diagnostic ignored "-Wunused-parameter"
#pragma clang diagnostic ignored "-Wunused-label"
#elif defined(__GNUC__) && !defined(__CLANG__)
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wunused-label"
#pragma GCC diagnostic ignored "-Wunused-but-set-variable"
#endif
#ifdef __cplusplus
extern "C" {
#endif
uint8_t lean_nat_dec_le(lean_object*, lean_object*);
lean_object* lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(lean_object*);
lean_object* lp_aeneas_Aeneas_Std_core_num_U32_wrapping__add(lean_object*, lean_object*);
uint8_t lean_nat_dec_eq(lean_object*, lean_object*);
uint8_t lean_nat_dec_lt(lean_object*, lean_object*);
lean_object* lp_aeneas_Aeneas_Std_UScalar_add(uint8_t, lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_template__freq__add(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_template__freq__add___boxed(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__chrome(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__chrome___boxed(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_keep__content(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_keep__content___boxed(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__drop__tag(lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__drop__tag___boxed(lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_to__lowercase__ascii(lean_object*);
static lean_once_cell_t lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__0_once = LEAN_ONCE_CELL_INITIALIZER;
static lean_object* lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__0;
static lean_once_cell_t lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__1_once = LEAN_ONCE_CELL_INITIALIZER;
static lean_object* lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__1;
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__safe__public__ipv4(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__safe__public__ipv4___boxed(lean_object*, lean_object*);
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_template__freq__add(lean_object* v_a_1_, lean_object* v_b_2_){
_start:
{
lean_object* v___x_3_; lean_object* v___x_4_; 
v___x_3_ = lp_aeneas_Aeneas_Std_core_num_U32_wrapping__add(v_a_1_, v_b_2_);
v___x_4_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_3_);
return v___x_4_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_template__freq__add___boxed(lean_object* v_a_5_, lean_object* v_b_6_){
_start:
{
lean_object* v_res_7_; 
v_res_7_ = lp_webfoldProof_webfold__math_template__freq__add(v_a_5_, v_b_6_);
lean_dec(v_b_6_);
lean_dec(v_a_5_);
return v_res_7_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__chrome(lean_object* v_freq_8_, lean_object* v_min__pages_9_){
_start:
{
uint8_t v___x_10_; lean_object* v___x_11_; lean_object* v___x_12_; 
v___x_10_ = lean_nat_dec_le(v_min__pages_9_, v_freq_8_);
v___x_11_ = lean_box(v___x_10_);
v___x_12_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_11_);
return v___x_12_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__chrome___boxed(lean_object* v_freq_13_, lean_object* v_min__pages_14_){
_start:
{
lean_object* v_res_15_; 
v_res_15_ = lp_webfoldProof_webfold__math_is__chrome(v_freq_13_, v_min__pages_14_);
lean_dec(v_min__pages_14_);
lean_dec(v_freq_13_);
return v_res_15_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_keep__content(lean_object* v_freq_16_, lean_object* v_min__pages_17_){
_start:
{
uint8_t v___x_18_; lean_object* v___x_19_; lean_object* v___x_20_; 
v___x_18_ = lean_nat_dec_lt(v_freq_16_, v_min__pages_17_);
v___x_19_ = lean_box(v___x_18_);
v___x_20_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_19_);
return v___x_20_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_keep__content___boxed(lean_object* v_freq_21_, lean_object* v_min__pages_22_){
_start:
{
lean_object* v_res_23_; 
v_res_23_ = lp_webfoldProof_webfold__math_keep__content(v_freq_21_, v_min__pages_22_);
lean_dec(v_min__pages_22_);
lean_dec(v_freq_21_);
return v_res_23_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__drop__tag(lean_object* v_tag__id_24_){
_start:
{
lean_object* v___x_25_; uint8_t v___x_26_; 
v___x_25_ = lean_unsigned_to_nat(1u);
v___x_26_ = lean_nat_dec_le(v___x_25_, v_tag__id_24_);
if (v___x_26_ == 0)
{
lean_object* v___x_27_; lean_object* v___x_28_; 
v___x_27_ = lean_box(v___x_26_);
v___x_28_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_27_);
return v___x_28_;
}
else
{
lean_object* v___x_29_; uint8_t v___x_30_; lean_object* v___x_31_; lean_object* v___x_32_; 
v___x_29_ = lean_unsigned_to_nat(17u);
v___x_30_ = lean_nat_dec_le(v_tag__id_24_, v___x_29_);
v___x_31_ = lean_box(v___x_30_);
v___x_32_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_31_);
return v___x_32_;
}
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__drop__tag___boxed(lean_object* v_tag__id_33_){
_start:
{
lean_object* v_res_34_; 
v_res_34_ = lp_webfoldProof_webfold__math_is__drop__tag(v_tag__id_33_);
lean_dec(v_tag__id_33_);
return v_res_34_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_to__lowercase__ascii(lean_object* v_b_35_){
_start:
{
lean_object* v___x_36_; uint8_t v___x_37_; 
v___x_36_ = lean_unsigned_to_nat(65u);
v___x_37_ = lean_nat_dec_le(v___x_36_, v_b_35_);
if (v___x_37_ == 0)
{
lean_object* v___x_38_; 
v___x_38_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v_b_35_);
return v___x_38_;
}
else
{
lean_object* v___x_39_; uint8_t v___x_40_; 
v___x_39_ = lean_unsigned_to_nat(90u);
v___x_40_ = lean_nat_dec_le(v_b_35_, v___x_39_);
if (v___x_40_ == 0)
{
lean_object* v___x_41_; 
v___x_41_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v_b_35_);
return v___x_41_;
}
else
{
uint8_t v___x_42_; lean_object* v___x_43_; lean_object* v___x_44_; 
v___x_42_ = 1;
v___x_43_ = lean_unsigned_to_nat(32u);
v___x_44_ = lp_aeneas_Aeneas_Std_UScalar_add(v___x_42_, v_b_35_, v___x_43_);
lean_dec(v_b_35_);
return v___x_44_;
}
}
}
}
static lean_object* _init_lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__0(void){
_start:
{
uint8_t v___x_45_; lean_object* v___x_46_; lean_object* v___x_47_; 
v___x_45_ = 1;
v___x_46_ = lean_box(v___x_45_);
v___x_47_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_46_);
return v___x_47_;
}
}
static lean_object* _init_lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__1(void){
_start:
{
uint8_t v___x_48_; lean_object* v___x_49_; lean_object* v___x_50_; 
v___x_48_ = 0;
v___x_49_ = lean_box(v___x_48_);
v___x_50_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_49_);
return v___x_50_;
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__safe__public__ipv4(lean_object* v_o0_51_, lean_object* v_o1_52_){
_start:
{
lean_object* v___x_53_; uint8_t v___x_54_; 
v___x_53_ = lean_unsigned_to_nat(127u);
v___x_54_ = lean_nat_dec_eq(v_o0_51_, v___x_53_);
if (v___x_54_ == 0)
{
lean_object* v___x_55_; uint8_t v___x_56_; 
v___x_55_ = lean_unsigned_to_nat(10u);
v___x_56_ = lean_nat_dec_eq(v_o0_51_, v___x_55_);
if (v___x_56_ == 0)
{
lean_object* v___x_57_; uint8_t v___x_58_; 
v___x_57_ = lean_unsigned_to_nat(172u);
v___x_58_ = lean_nat_dec_eq(v_o0_51_, v___x_57_);
if (v___x_58_ == 0)
{
lean_object* v___x_59_; uint8_t v___x_60_; 
v___x_59_ = lean_unsigned_to_nat(192u);
v___x_60_ = lean_nat_dec_eq(v_o0_51_, v___x_59_);
if (v___x_60_ == 0)
{
lean_object* v___x_61_; uint8_t v___x_62_; 
v___x_61_ = lean_unsigned_to_nat(169u);
v___x_62_ = lean_nat_dec_eq(v_o0_51_, v___x_61_);
if (v___x_62_ == 0)
{
lean_object* v___x_63_; uint8_t v___x_64_; 
v___x_63_ = lean_unsigned_to_nat(0u);
v___x_64_ = lean_nat_dec_eq(v_o0_51_, v___x_63_);
if (v___x_64_ == 0)
{
lean_object* v___x_65_; uint8_t v___x_66_; 
v___x_65_ = lean_unsigned_to_nat(224u);
v___x_66_ = lean_nat_dec_le(v___x_65_, v_o0_51_);
if (v___x_66_ == 0)
{
lean_object* v___x_67_; 
v___x_67_ = lean_obj_once(&lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__0, &lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__0_once, _init_lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__0);
return v___x_67_;
}
else
{
lean_object* v___x_68_; lean_object* v___x_69_; 
v___x_68_ = lean_box(v___x_64_);
v___x_69_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_68_);
return v___x_69_;
}
}
else
{
lean_object* v___x_70_; lean_object* v___x_71_; 
v___x_70_ = lean_box(v___x_62_);
v___x_71_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_70_);
return v___x_71_;
}
}
else
{
lean_object* v___x_72_; uint8_t v___x_73_; 
v___x_72_ = lean_unsigned_to_nat(254u);
v___x_73_ = lean_nat_dec_eq(v_o1_52_, v___x_72_);
if (v___x_73_ == 0)
{
lean_object* v___x_74_; uint8_t v___x_75_; 
v___x_74_ = lean_unsigned_to_nat(0u);
v___x_75_ = lean_nat_dec_eq(v_o0_51_, v___x_74_);
if (v___x_75_ == 0)
{
lean_object* v___x_76_; uint8_t v___x_77_; 
v___x_76_ = lean_unsigned_to_nat(224u);
v___x_77_ = lean_nat_dec_le(v___x_76_, v_o0_51_);
if (v___x_77_ == 0)
{
lean_object* v___x_78_; lean_object* v___x_79_; 
v___x_78_ = lean_box(v___x_62_);
v___x_79_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_78_);
return v___x_79_;
}
else
{
lean_object* v___x_80_; lean_object* v___x_81_; 
v___x_80_ = lean_box(v___x_75_);
v___x_81_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_80_);
return v___x_81_;
}
}
else
{
lean_object* v___x_82_; lean_object* v___x_83_; 
v___x_82_ = lean_box(v___x_73_);
v___x_83_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_82_);
return v___x_83_;
}
}
else
{
lean_object* v___x_84_; lean_object* v___x_85_; 
v___x_84_ = lean_box(v___x_60_);
v___x_85_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_84_);
return v___x_85_;
}
}
}
else
{
lean_object* v___x_86_; uint8_t v___x_87_; 
v___x_86_ = lean_unsigned_to_nat(168u);
v___x_87_ = lean_nat_dec_eq(v_o1_52_, v___x_86_);
if (v___x_87_ == 0)
{
lean_object* v___x_88_; uint8_t v___x_89_; 
v___x_88_ = lean_unsigned_to_nat(169u);
v___x_89_ = lean_nat_dec_eq(v_o0_51_, v___x_88_);
if (v___x_89_ == 0)
{
lean_object* v___x_90_; uint8_t v___x_91_; 
v___x_90_ = lean_unsigned_to_nat(0u);
v___x_91_ = lean_nat_dec_eq(v_o0_51_, v___x_90_);
if (v___x_91_ == 0)
{
lean_object* v___x_92_; uint8_t v___x_93_; 
v___x_92_ = lean_unsigned_to_nat(224u);
v___x_93_ = lean_nat_dec_le(v___x_92_, v_o0_51_);
if (v___x_93_ == 0)
{
lean_object* v___x_94_; lean_object* v___x_95_; 
v___x_94_ = lean_box(v___x_60_);
v___x_95_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_94_);
return v___x_95_;
}
else
{
lean_object* v___x_96_; lean_object* v___x_97_; 
v___x_96_ = lean_box(v___x_91_);
v___x_97_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_96_);
return v___x_97_;
}
}
else
{
lean_object* v___x_98_; lean_object* v___x_99_; 
v___x_98_ = lean_box(v___x_89_);
v___x_99_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_98_);
return v___x_99_;
}
}
else
{
lean_object* v___x_100_; uint8_t v___x_101_; 
v___x_100_ = lean_unsigned_to_nat(254u);
v___x_101_ = lean_nat_dec_eq(v_o1_52_, v___x_100_);
if (v___x_101_ == 0)
{
lean_object* v___x_102_; uint8_t v___x_103_; 
v___x_102_ = lean_unsigned_to_nat(0u);
v___x_103_ = lean_nat_dec_eq(v_o0_51_, v___x_102_);
if (v___x_103_ == 0)
{
lean_object* v___x_104_; uint8_t v___x_105_; 
v___x_104_ = lean_unsigned_to_nat(224u);
v___x_105_ = lean_nat_dec_le(v___x_104_, v_o0_51_);
if (v___x_105_ == 0)
{
lean_object* v___x_106_; lean_object* v___x_107_; 
v___x_106_ = lean_box(v___x_89_);
v___x_107_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_106_);
return v___x_107_;
}
else
{
lean_object* v___x_108_; lean_object* v___x_109_; 
v___x_108_ = lean_box(v___x_103_);
v___x_109_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_108_);
return v___x_109_;
}
}
else
{
lean_object* v___x_110_; lean_object* v___x_111_; 
v___x_110_ = lean_box(v___x_101_);
v___x_111_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_110_);
return v___x_111_;
}
}
else
{
lean_object* v___x_112_; lean_object* v___x_113_; 
v___x_112_ = lean_box(v___x_87_);
v___x_113_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_112_);
return v___x_113_;
}
}
}
else
{
lean_object* v___x_114_; lean_object* v___x_115_; 
v___x_114_ = lean_box(v___x_58_);
v___x_115_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_114_);
return v___x_115_;
}
}
}
else
{
lean_object* v___x_116_; uint8_t v___x_117_; 
v___x_116_ = lean_unsigned_to_nat(16u);
v___x_117_ = lean_nat_dec_le(v___x_116_, v_o1_52_);
if (v___x_117_ == 0)
{
lean_object* v___x_118_; uint8_t v___x_119_; 
v___x_118_ = lean_unsigned_to_nat(192u);
v___x_119_ = lean_nat_dec_eq(v_o0_51_, v___x_118_);
if (v___x_119_ == 0)
{
lean_object* v___x_120_; uint8_t v___x_121_; 
v___x_120_ = lean_unsigned_to_nat(169u);
v___x_121_ = lean_nat_dec_eq(v_o0_51_, v___x_120_);
if (v___x_121_ == 0)
{
lean_object* v___x_122_; uint8_t v___x_123_; 
v___x_122_ = lean_unsigned_to_nat(0u);
v___x_123_ = lean_nat_dec_eq(v_o0_51_, v___x_122_);
if (v___x_123_ == 0)
{
lean_object* v___x_124_; uint8_t v___x_125_; 
v___x_124_ = lean_unsigned_to_nat(224u);
v___x_125_ = lean_nat_dec_le(v___x_124_, v_o0_51_);
if (v___x_125_ == 0)
{
lean_object* v___x_126_; lean_object* v___x_127_; 
v___x_126_ = lean_box(v___x_58_);
v___x_127_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_126_);
return v___x_127_;
}
else
{
lean_object* v___x_128_; lean_object* v___x_129_; 
v___x_128_ = lean_box(v___x_123_);
v___x_129_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_128_);
return v___x_129_;
}
}
else
{
lean_object* v___x_130_; lean_object* v___x_131_; 
v___x_130_ = lean_box(v___x_121_);
v___x_131_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_130_);
return v___x_131_;
}
}
else
{
lean_object* v___x_132_; uint8_t v___x_133_; 
v___x_132_ = lean_unsigned_to_nat(254u);
v___x_133_ = lean_nat_dec_eq(v_o1_52_, v___x_132_);
if (v___x_133_ == 0)
{
lean_object* v___x_134_; uint8_t v___x_135_; 
v___x_134_ = lean_unsigned_to_nat(0u);
v___x_135_ = lean_nat_dec_eq(v_o0_51_, v___x_134_);
if (v___x_135_ == 0)
{
lean_object* v___x_136_; uint8_t v___x_137_; 
v___x_136_ = lean_unsigned_to_nat(224u);
v___x_137_ = lean_nat_dec_le(v___x_136_, v_o0_51_);
if (v___x_137_ == 0)
{
lean_object* v___x_138_; lean_object* v___x_139_; 
v___x_138_ = lean_box(v___x_121_);
v___x_139_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_138_);
return v___x_139_;
}
else
{
lean_object* v___x_140_; lean_object* v___x_141_; 
v___x_140_ = lean_box(v___x_135_);
v___x_141_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_140_);
return v___x_141_;
}
}
else
{
lean_object* v___x_142_; lean_object* v___x_143_; 
v___x_142_ = lean_box(v___x_133_);
v___x_143_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_142_);
return v___x_143_;
}
}
else
{
lean_object* v___x_144_; lean_object* v___x_145_; 
v___x_144_ = lean_box(v___x_119_);
v___x_145_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_144_);
return v___x_145_;
}
}
}
else
{
lean_object* v___x_146_; uint8_t v___x_147_; 
v___x_146_ = lean_unsigned_to_nat(168u);
v___x_147_ = lean_nat_dec_eq(v_o1_52_, v___x_146_);
if (v___x_147_ == 0)
{
lean_object* v___x_148_; uint8_t v___x_149_; 
v___x_148_ = lean_unsigned_to_nat(169u);
v___x_149_ = lean_nat_dec_eq(v_o0_51_, v___x_148_);
if (v___x_149_ == 0)
{
lean_object* v___x_150_; uint8_t v___x_151_; 
v___x_150_ = lean_unsigned_to_nat(0u);
v___x_151_ = lean_nat_dec_eq(v_o0_51_, v___x_150_);
if (v___x_151_ == 0)
{
lean_object* v___x_152_; uint8_t v___x_153_; 
v___x_152_ = lean_unsigned_to_nat(224u);
v___x_153_ = lean_nat_dec_le(v___x_152_, v_o0_51_);
if (v___x_153_ == 0)
{
lean_object* v___x_154_; lean_object* v___x_155_; 
v___x_154_ = lean_box(v___x_119_);
v___x_155_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_154_);
return v___x_155_;
}
else
{
lean_object* v___x_156_; lean_object* v___x_157_; 
v___x_156_ = lean_box(v___x_151_);
v___x_157_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_156_);
return v___x_157_;
}
}
else
{
lean_object* v___x_158_; lean_object* v___x_159_; 
v___x_158_ = lean_box(v___x_149_);
v___x_159_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_158_);
return v___x_159_;
}
}
else
{
lean_object* v___x_160_; uint8_t v___x_161_; 
v___x_160_ = lean_unsigned_to_nat(254u);
v___x_161_ = lean_nat_dec_eq(v_o1_52_, v___x_160_);
if (v___x_161_ == 0)
{
lean_object* v___x_162_; uint8_t v___x_163_; 
v___x_162_ = lean_unsigned_to_nat(0u);
v___x_163_ = lean_nat_dec_eq(v_o0_51_, v___x_162_);
if (v___x_163_ == 0)
{
lean_object* v___x_164_; uint8_t v___x_165_; 
v___x_164_ = lean_unsigned_to_nat(224u);
v___x_165_ = lean_nat_dec_le(v___x_164_, v_o0_51_);
if (v___x_165_ == 0)
{
lean_object* v___x_166_; lean_object* v___x_167_; 
v___x_166_ = lean_box(v___x_149_);
v___x_167_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_166_);
return v___x_167_;
}
else
{
lean_object* v___x_168_; lean_object* v___x_169_; 
v___x_168_ = lean_box(v___x_163_);
v___x_169_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_168_);
return v___x_169_;
}
}
else
{
lean_object* v___x_170_; lean_object* v___x_171_; 
v___x_170_ = lean_box(v___x_161_);
v___x_171_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_170_);
return v___x_171_;
}
}
else
{
lean_object* v___x_172_; lean_object* v___x_173_; 
v___x_172_ = lean_box(v___x_147_);
v___x_173_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_172_);
return v___x_173_;
}
}
}
else
{
lean_object* v___x_174_; lean_object* v___x_175_; 
v___x_174_ = lean_box(v___x_117_);
v___x_175_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_174_);
return v___x_175_;
}
}
}
else
{
lean_object* v___x_176_; uint8_t v___x_177_; 
v___x_176_ = lean_unsigned_to_nat(31u);
v___x_177_ = lean_nat_dec_le(v_o1_52_, v___x_176_);
if (v___x_177_ == 0)
{
lean_object* v___x_178_; uint8_t v___x_179_; 
v___x_178_ = lean_unsigned_to_nat(192u);
v___x_179_ = lean_nat_dec_eq(v_o0_51_, v___x_178_);
if (v___x_179_ == 0)
{
lean_object* v___x_180_; uint8_t v___x_181_; 
v___x_180_ = lean_unsigned_to_nat(169u);
v___x_181_ = lean_nat_dec_eq(v_o0_51_, v___x_180_);
if (v___x_181_ == 0)
{
lean_object* v___x_182_; uint8_t v___x_183_; 
v___x_182_ = lean_unsigned_to_nat(0u);
v___x_183_ = lean_nat_dec_eq(v_o0_51_, v___x_182_);
if (v___x_183_ == 0)
{
lean_object* v___x_184_; uint8_t v___x_185_; 
v___x_184_ = lean_unsigned_to_nat(224u);
v___x_185_ = lean_nat_dec_le(v___x_184_, v_o0_51_);
if (v___x_185_ == 0)
{
lean_object* v___x_186_; lean_object* v___x_187_; 
v___x_186_ = lean_box(v___x_117_);
v___x_187_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_186_);
return v___x_187_;
}
else
{
lean_object* v___x_188_; lean_object* v___x_189_; 
v___x_188_ = lean_box(v___x_183_);
v___x_189_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_188_);
return v___x_189_;
}
}
else
{
lean_object* v___x_190_; lean_object* v___x_191_; 
v___x_190_ = lean_box(v___x_181_);
v___x_191_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_190_);
return v___x_191_;
}
}
else
{
lean_object* v___x_192_; uint8_t v___x_193_; 
v___x_192_ = lean_unsigned_to_nat(254u);
v___x_193_ = lean_nat_dec_eq(v_o1_52_, v___x_192_);
if (v___x_193_ == 0)
{
lean_object* v___x_194_; uint8_t v___x_195_; 
v___x_194_ = lean_unsigned_to_nat(0u);
v___x_195_ = lean_nat_dec_eq(v_o0_51_, v___x_194_);
if (v___x_195_ == 0)
{
lean_object* v___x_196_; uint8_t v___x_197_; 
v___x_196_ = lean_unsigned_to_nat(224u);
v___x_197_ = lean_nat_dec_le(v___x_196_, v_o0_51_);
if (v___x_197_ == 0)
{
lean_object* v___x_198_; lean_object* v___x_199_; 
v___x_198_ = lean_box(v___x_181_);
v___x_199_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_198_);
return v___x_199_;
}
else
{
lean_object* v___x_200_; lean_object* v___x_201_; 
v___x_200_ = lean_box(v___x_195_);
v___x_201_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_200_);
return v___x_201_;
}
}
else
{
lean_object* v___x_202_; lean_object* v___x_203_; 
v___x_202_ = lean_box(v___x_193_);
v___x_203_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_202_);
return v___x_203_;
}
}
else
{
lean_object* v___x_204_; lean_object* v___x_205_; 
v___x_204_ = lean_box(v___x_179_);
v___x_205_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_204_);
return v___x_205_;
}
}
}
else
{
lean_object* v___x_206_; uint8_t v___x_207_; 
v___x_206_ = lean_unsigned_to_nat(168u);
v___x_207_ = lean_nat_dec_eq(v_o1_52_, v___x_206_);
if (v___x_207_ == 0)
{
lean_object* v___x_208_; uint8_t v___x_209_; 
v___x_208_ = lean_unsigned_to_nat(169u);
v___x_209_ = lean_nat_dec_eq(v_o0_51_, v___x_208_);
if (v___x_209_ == 0)
{
lean_object* v___x_210_; uint8_t v___x_211_; 
v___x_210_ = lean_unsigned_to_nat(0u);
v___x_211_ = lean_nat_dec_eq(v_o0_51_, v___x_210_);
if (v___x_211_ == 0)
{
lean_object* v___x_212_; uint8_t v___x_213_; 
v___x_212_ = lean_unsigned_to_nat(224u);
v___x_213_ = lean_nat_dec_le(v___x_212_, v_o0_51_);
if (v___x_213_ == 0)
{
lean_object* v___x_214_; lean_object* v___x_215_; 
v___x_214_ = lean_box(v___x_179_);
v___x_215_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_214_);
return v___x_215_;
}
else
{
lean_object* v___x_216_; lean_object* v___x_217_; 
v___x_216_ = lean_box(v___x_211_);
v___x_217_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_216_);
return v___x_217_;
}
}
else
{
lean_object* v___x_218_; lean_object* v___x_219_; 
v___x_218_ = lean_box(v___x_209_);
v___x_219_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_218_);
return v___x_219_;
}
}
else
{
lean_object* v___x_220_; uint8_t v___x_221_; 
v___x_220_ = lean_unsigned_to_nat(254u);
v___x_221_ = lean_nat_dec_eq(v_o1_52_, v___x_220_);
if (v___x_221_ == 0)
{
lean_object* v___x_222_; uint8_t v___x_223_; 
v___x_222_ = lean_unsigned_to_nat(0u);
v___x_223_ = lean_nat_dec_eq(v_o0_51_, v___x_222_);
if (v___x_223_ == 0)
{
lean_object* v___x_224_; uint8_t v___x_225_; 
v___x_224_ = lean_unsigned_to_nat(224u);
v___x_225_ = lean_nat_dec_le(v___x_224_, v_o0_51_);
if (v___x_225_ == 0)
{
lean_object* v___x_226_; lean_object* v___x_227_; 
v___x_226_ = lean_box(v___x_209_);
v___x_227_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_226_);
return v___x_227_;
}
else
{
lean_object* v___x_228_; lean_object* v___x_229_; 
v___x_228_ = lean_box(v___x_223_);
v___x_229_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_228_);
return v___x_229_;
}
}
else
{
lean_object* v___x_230_; lean_object* v___x_231_; 
v___x_230_ = lean_box(v___x_221_);
v___x_231_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_230_);
return v___x_231_;
}
}
else
{
lean_object* v___x_232_; lean_object* v___x_233_; 
v___x_232_ = lean_box(v___x_207_);
v___x_233_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_232_);
return v___x_233_;
}
}
}
else
{
lean_object* v___x_234_; lean_object* v___x_235_; 
v___x_234_ = lean_box(v___x_177_);
v___x_235_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_234_);
return v___x_235_;
}
}
}
else
{
lean_object* v___x_236_; lean_object* v___x_237_; 
v___x_236_ = lean_box(v___x_56_);
v___x_237_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_236_);
return v___x_237_;
}
}
}
}
else
{
lean_object* v___x_238_; lean_object* v___x_239_; 
v___x_238_ = lean_box(v___x_54_);
v___x_239_ = lp_aeneas_Aeneas_Data_Coinductive_ITree_ret___redArg(v___x_238_);
return v___x_239_;
}
}
else
{
lean_object* v___x_240_; 
v___x_240_ = lean_obj_once(&lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__1, &lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__1_once, _init_lp_webfoldProof_webfold__math_is__safe__public__ipv4___closed__1);
return v___x_240_;
}
}
}
LEAN_EXPORT lean_object* lp_webfoldProof_webfold__math_is__safe__public__ipv4___boxed(lean_object* v_o0_241_, lean_object* v_o1_242_){
_start:
{
lean_object* v_res_243_; 
v_res_243_ = lp_webfoldProof_webfold__math_is__safe__public__ipv4(v_o0_241_, v_o1_242_);
lean_dec(v_o1_242_);
lean_dec(v_o0_241_);
return v_res_243_;
}
}
lean_object* runtime_initialize_Init(uint8_t builtin);
lean_object* runtime_initialize_aeneas_Aeneas(uint8_t builtin);
static bool _G_runtime_initialized = false;
LEAN_EXPORT lean_object* runtime_initialize_webfoldProof_WebfoldMath(uint8_t builtin) {
lean_object * res;
if (_G_runtime_initialized) return lean_io_result_mk_ok(lean_box(0));
_G_runtime_initialized = true;
res = runtime_initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = runtime_initialize_aeneas_Aeneas(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
return lean_io_result_mk_ok(lean_box(0));
}
lean_object* runtime_initialize_Init(uint8_t builtin);
static bool _G_meta_initialized = false;
LEAN_EXPORT lean_object* meta_initialize_webfoldProof_WebfoldMath(uint8_t builtin) {
lean_object * res;
if (_G_meta_initialized) return lean_io_result_mk_ok(lean_box(0));
_G_meta_initialized = true;
res = runtime_initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
return lean_io_result_mk_ok(lean_box(0));
}
lean_object* initialize_Init(uint8_t builtin);
lean_object* initialize_Init(uint8_t builtin);
lean_object* initialize_aeneas_Aeneas(uint8_t builtin);
static bool _G_initialized = false;
LEAN_EXPORT lean_object* initialize_webfoldProof_WebfoldMath(uint8_t builtin) {
lean_object * res;
if (_G_initialized) return lean_io_result_mk_ok(lean_box(0));
_G_initialized = true;
res = initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_Init(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = initialize_aeneas_Aeneas(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = runtime_initialize_webfoldProof_WebfoldMath(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
res = meta_initialize_webfoldProof_WebfoldMath(builtin);
if (lean_io_result_is_error(res)) return res;
lean_dec_ref(res);
return initialize_webfoldProof_WebfoldMath(builtin);
}
#ifdef __cplusplus
}
#endif
