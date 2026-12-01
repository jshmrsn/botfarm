"""Articulated farmer wardrobe. Each mesh is authored around its attachment joint."""
from geometry import Model, WHITE, TAU
import math

def farmer_models():
    parts={}
    def part(name):
        m=Model();parts[name]=m;return m
    # The head socket is just below the chin. Rings shape cheeks, brow, jaw and crown.
    m=part("face")
    m.rings([(0,.015,.045,.080,.080),(0,.065,.044,.155,.137),(0,.16,.017,.222,.178),(0,.27,0,.235,.198),(0,.36,-.012,.227,.195),(0,.45,-.023,.196,.168),(0,.505,-.019,.10,.10)],WHITE,18)
    for s in [-1,1]:
        m.blob((s*.219,.214,-.006),(.046,.070,.041),WHITE,9,5)
    m.blob((0,.199,.186),(.047,.063,.052),WHITE,10,5)
    m.rings([(0,-.076,0,.085,.081),(0,.068,.011,.10,.089)],WHITE,12)
    m=part("features")
    for s in [-1,1]:
        m.blob((s*.092,.255,.177),(.052,.031,.024),"faf6e9",10,5)
        m.blob((s*.091,.313,.173),(.058,.014,.017),"5c4235",8,4)
        m.blob((s*.093,.253,.200),(.019,.023,.009),"36403a",9,4)
        m.blob((s*.085,.260,.208),(.006,.007,.004),"fff9df",7,3)
    m.rod((-.048,.127,.189),(0,.119,.200),.008,.009,"a26d61",7)
    m.rod((0,.119,.200),(.051,.131,.188),.009,.006,"a26d61",7)
    m=part("iris")
    for s in [-1,1]: m.blob((s*.092,.254,.198),(.026,.026,.008),WHITE,10,4)
    for key in ["crop","sweep","bun","curls","bald"]:
        m=Model()
        if key=="bald": continue
        parts["hair-"+key]=m
        # A scalloped hairline leaves the face clear and covers the occiput and temples.
        n=20
        def hairline(i):
            a=TAU*i/n
            return .171+.172*max(0,math.cos(a))+.012*math.sin(3*a+.3)
        loops=[]
        for t in (0,.38,.68,.88,1):
            loop=[]
            for i in range(n):
                a=TAU*i/n
                rad=math.cos(t*1.52)
                loop.append((.246*math.sin(a)*rad,hairline(i)+(.526-hairline(i))*math.sin(t*1.57),-.012+.206*math.cos(a)*rad))
            loops.append(loop)
        for lo,hi in zip(loops,loops[1:]):
            for i in range(n): m.quad(lo[i],lo[(i+1)%n],hi[(i+1)%n],hi[i],WHITE)
        if key=="sweep":
            for i in range(6):
                m.blob((-.14+i*.047,.399-i*.012,.141-i*.006),(.080,.067,.067),WHITE,8,4,i*.2)
            m.blob((.177,.30,.052),(.074,.10,.082),WHITE,9,4)
        elif key=="bun":
            m.blob((0,.48,-.177),(.148,.15,.142),WHITE,12,6)
            m.blob((.02,.52,-.193),(.110,.13,.12),WHITE,9,5,.3)
        elif key=="curls":
            for row in range(2):
                for i in range(13):
                    a=i*TAU/13+row*.18
                    m.blob((.20*math.sin(a)*(1-row*.23),.32+.105*row+.048*math.cos(a),-.02+.173*math.cos(a)),(.086,.09,.078),WHITE,7,4,a)
        else:
            for i in range(5): m.blob((-.135+i*.061,.408+.017*i,.119),(.075,.067,.070),WHITE,7,4,i)
    # Clip the crown underneath a hat while retaining fringe and sideburns.
    for key in ["crop","sweep","bun","curls"]:
        tucked=part("hair-"+key+"-tucked")
        for tri,col in parts["hair-"+key].tris:
            polygon=[]
            for a,b in zip(tri,tri[1:]+tri[:1]):
                if a[1]<.387: polygon.append(a)
                if (a[1]<.387)!=(b[1]<.387):
                    t=(.387-a[1])/(b[1]-a[1])
                    polygon.append(tuple(x+(y-x)*t for x,y in zip(a,b)))
            for i in range(1,len(polygon)-1): tucked.tri(polygon[0],polygon[i],polygon[i+1],col)
    m=part("hat-straw")
    m.rings([(0,.376,-.01,.36,.33),(0,.39,-.012,.37,.325),(0,.409,-.01,.23,.21),(0,.526,-.015,.217,.198),(0,.571,-.01,.168,.139)],"d5af6d",20)
    m.rings([(0,.404,-.012,.232,.212),(0,.442,-.013,.228,.209)],"895c42",20)
    m=part("hat-scarf")
    m.rings([(0,.346,-.02,.245,.21),(0,.398,-.019,.236,.215),(0,.495,-.04,.178,.165),(0,.527,-.056,.08,.08)],"cc735d",16)
    m.blob((.17,.302,-.137),(.064,.062,.060),"be6552")
    m.rod((.17,.32,-.13),(.23,.18,-.21),.056,.01,"d78369")
    for outfit in ["overalls","apron","jacket"]:
        m=part("torso-"+outfit)
        m.rings([(0,.795,-.001,.19,.132),(0,.86,0,.217,.146),(0,1.08,-.003,.202,.135),(0,1.25,-.005,.255,.156),(0,1.34,-.004,.235,.135),(0,1.375,.002,.111,.095)],WHITE,14)
        m=part("detail-"+outfit)
        if outfit=="overalls":
            m.box((0,1.054,.129),(.268,.247,.037),"344f60")
            for s in [-1,1]:
                m.rod((s*.104,1.15,.152),(s*.14,1.34,.075),.024,.029,"385869",6)
                m.blob((s*.104,1.15,.17),(.014,.014,.008),"e0b56c",7,4)
            m.box((0,1.046,.151),(.149,.079,.014),"456679")
            m.rings([(0,.83,0,.218,.153),(0,.968,.002,.216,.148)],"385566",14)
        if outfit=="apron":
            m.rings([(0,.71,0,.241,.167),(0,.91,0,.216,.152),(0,.98,0,.209,.145)],"dfca9d",13)
            m.box((0,1.055,.138),(.301,.24,.028),"e6d6ad")
            m.box((.034,.837,.162),(.18,.077,.022),"b49c74")
            for s in [-1,1]: m.rod((s*.133,1.155,.145),(s*.105,1.345,.066),.012,.014,"dfca9d",6)
        if outfit=="jacket":
            m.tri((-.16,1.33,.102),(0,1.045,.159),(.145,1.34,.104),"e8ddbe")
            m.rod((-.156,1.327,.11),(0,1.044,.159),.014,.011,"8a7463")
            m.rod((.147,1.332,.11),(0,1.044,.159),.014,.011,"8a7463")
            for j in range(3): m.blob((.01,.90+.082*j,.15),(.015,.015,.009),"c9a264",7,3)
    m=part("upper-arm")
    m.rings([(0,-.217,0,.078,.073),(0,-.165,0,.088,.083),(0,-.05,0,.102,.101),(0,.024,0,.077,.079),(0,.044,0,.045,.052)],WHITE,11)
    m=part("forearm")
    m.rings([(0,-.235,.008,.057,.055),(0,-.134,.003,.072,.07),(0,-.035,0,.081,.075),(0,.018,0,.071,.069)],WHITE,10)
    m.blob((0,-.257,.018),(.064,.090,.061),WHITE,10,5)
    m.blob((.026,-.241,.064),(.033,.050,.037),WHITE,8,4)
    m=part("thigh")
    m.rings([(0,-.39,.003,.089,.092),(0,-.25,0,.102,.099),(0,-.07,0,.122,.115),(0,.028,0,.105,.113)],"405562",12)
    m=part("shin")
    m.rings([(0,-.303,-.004,.075,.078),(0,-.18,.002,.094,.084),(0,.02,0,.092,.093)],"465b66",11)
    m.rings([(0,-.405,.057,.095,.154),(0,-.366,.058,.099,.156),(0,-.30,.025,.089,.111),(0,-.212,0,.087,.088)],"75503d",11)
    m.rings([(0,-.415,.056,.097,.157),(0,-.382,.056,.098,.158)],"4c4335",11)
    return parts
