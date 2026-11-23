//! Language codes for the lang rules: the ISO 639-1 two-letter codes, and the ISO 639-2 three-letter
//! codes (both bibliographic and terminology forms) together with the three-letter codes of
//! ISO 639-3 that are in common use for web content. The three-letter table is a curated subset of
//! the full ISO 639-3 register (about 7,900 codes), so a valid but uncommon three-letter code can
//! be reported as unknown.

const ISO_639_1: &str = "aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce \
ch co cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha \
he hi ho hr ht hu hy hz ia id ie ig ii ik io is it iu ja jv ka kg ki kj kk kl km kn ko kr ks ku kv \
kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn mr ms mt my na nb nd ne ng nl nn no nr nv ny oc \
oj om or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg si sk sl sm sn so sq sr ss st su sv sw \
ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu";

const ISO_639_3: &str = "aar abk ace ach ada ady afa afh afr ain aka akk alb sqi ale alg alt amh \
ang anp apa ara arc arg arm hye arn arp art arw asm ast ath aus ava ave awa aym aze bad bai bak \
bal bam ban baq eus bas bat bej bel bem ben ber bho bih bik bin bis bla bnt bos bra bre btk bua \
bug bul bur mya byn cad cai car cat cau ceb cel cha chb che chg chi zho chk chm chn cho chp chr chu \
chv chy cmc cmn cnr cop cor cos cpe cpf cpp cre crh crp csb cus cze ces dak dan dar day del den dgr \
din div doi dra dsb dua dum dut nld dyu dzo efi egy eka elx eng enm epo est ewe ewo fan fao fat fij \
fil fin fiu fon fre fra frm fro frr frs fry ful fur gaa gan gay gba gem geo kat ger deu gez gil gla \
gle glg glv gmh goh gon gor got grb grc gre ell grn gsw guj gwi hai hak hat hau haw hbs heb her hil \
him hin hit hmn hmo hrv hsb hsn hun hup iba ibo ice isl ido iii ijo iku ile ilo ina inc ind ine inh \
ipk ira iro ita jav jbo jpn jpr jrb kaa kab kac kal kam kan kar kas kau kaw kaz kbd kha khi khm kho \
kik kin kir kmb kok kom kon kor kos kpe krc krl kro kru kua kum kur kut lad lah lam lao lat lav lez \
lim lin lit lol loz ltz lua lub lug lui lun luo lus mac mkd mad mag mah mai mak mal man mao mri map \
mar mas may msa mdf mdr men mga mic min mis mkh mlg mlt mnc mni mno moh mon mos mul mun mus mwl mwr \
myn myv nah nai nan nap nau nav nbl nde ndo nds nep new nia nic niu nno nob nog non nor nqo nso nub \
nwc nya nym nyn nyo nzi oci oji ori orm osa oss ota oto paa pag pal pam pan pap pau peo per fas phi \
phn pli pol pon por pra pro pus que raj rap rar roa roh rom rum ron run rup rus sad sag sah sai sal \
sam san sas sat scn sco sel sem sga sgn shn sid sin sio sit sla slo slk slv sma sme smi smj smn smo \
sms sna snd snk sog som son sot spa srd srn srp srr ssa ssw suk sun sus sux swa swe syc syr tah tai \
tam tat tel tem ter tet tgk tgl tha tib bod tig tir tiv tkl tlh tli tmh tog ton tpi tsi tsn tso tuk \
tum tup tur tut tvl twi tyv udm uga uig ukr umb und urd uzb vai ven vie vol vot wak wal war was wel \
cym wen wln wol wuu xal xho yao yap yid yor ypk yue zap zen zha zho znd zul zun zxx zza";

/// Whether `code` is a known ISO 639 language code. The caller passes the primary subtag, lower-cased.
pub fn is_valid_language(code: &str) -> bool {
    match code.len() {
        2 => ISO_639_1.split_ascii_whitespace().any(|c| c == code),
        3 => ISO_639_3.split_ascii_whitespace().any(|c| c == code),
        _ => false,
    }
}
