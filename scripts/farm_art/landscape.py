"""Original timber, orchard, stone and field models for the farm."""
import math
import random
from geometry import Model, TAU, shade

WOOD="8c5938"; BARK="66442e"; OAK="b88650"; IVORY="f3dfae"; GREEN="61844c"
CLAY="ae583b"; IRON="55656b"; BRASS="d7a550"; SOIL="875f40"

def tree(seed,pine=False):
    r=random.Random(seed); m=Model()
    m.rod((0,0,0),(.07,2.4,-.08),.29,.13,BARK)
    for i in range(5):
        a=i*TAU/5
        m.rod((0,.24,0),(.44*math.sin(a),.04,.44*math.cos(a)),.18,.08,BARK)
    if pine:
        for i,col in enumerate(["395d4b","497353","60815b","779569"]):
            y=1+i*.65; rad=1.5-i*.29
            m.rings([(0,y,0,rad*.86,rad*.86),(0,y+.19,0,rad,rad),(.04,y+1.65,0,.03,.03)],col,10,i*.55)
    else:
        for i in range(7):
            a=TAU*i/7; rad=r.uniform(.65,1.05); x,z=rad*math.sin(a),rad*math.cos(a)
            y=r.uniform(2.2,2.9)
            m.rod((.06,.9,0),(x,y,z),.16,.09,WOOD)
            m.blob((x,y+.12,z),(1.05,.91,1.04),r.choice(["708e43","819b4b","91a957","688647","849c54"]),8,4,a)
        m.blob((.02,3.55,.02),(1.18,.83,1.09),"99ac59",9,4)
        for i in range(9):
            a=r.random()*TAU
            m.blob((math.sin(a)*1.44,2.7+r.random()*.32,math.cos(a)*1.44),(.33,.31,.34),"92a952",7,3)
    return m

def rock(seed,big):
    r=random.Random(seed); m=Model()
    for x,z,h in [(-.42,.16,.60),(.30,-.18,.90),(.70,.40,.34),(-.56,-.52,.47)]:
        k=1 if big else .4
        m.blob((x*k,h*.57*k,z*k),((h+.21)*k,h*k,(h+.12)*k),r.choice(["93948a","aaa394","8b8b83","a6a69a"]),7,3,r.random()*2)
    return m

def tomato():
    m=Model()
    m.blob((0,.16,0),(.20,.17,.19),"c44e36",10,5)
    for i in range(5):
        a=i*TAU/5
        m.rod((0,.31,0),(.11*math.sin(a),.29,.11*math.cos(a)),.032,.008,GREEN,5)
    return m

def tool(key):
    m=Model()
    m.rod((0,0,0),(.06,.98,0),.045,.04,WOOD)
    m.rod((0,.01,0),(.012,.16,0),.05,.046,BARK)
    if key=="axe":
        m.rings([(-.09,.75,0,.14,.037),(-.09,.85,0,.19,.055),(-.06,.96,0,.16,.045),(-.03,1.01,0,.12,.038)],IRON,8)
        m.rod((-.23,.77,0),(-.23,.96,0),.028,.03,"b8c2c1")
    elif key=="pickaxe":
        for side in (-1,1):
            m.rod((.05,.95,0),(.05+side*.24,.91,0),.068,.044,IRON,6)
            m.rod((.05+side*.24,.91,0),(.05+side*.39,.79,0),.044,.009,IRON,6)
    else:
        m.rod((.05,.94,0),(-.22,.93,0),.046,.05,IRON,7)
        m.box((-.22,.85,0),(.05,.17,.19),IRON)
    return m

def plot(stage):
    m=Model()
    m.box((0,.055,0),(1.25,.11,1.25),SOIL)
    for x in [-.42,0,.42]:
        m.box((x,.13,0),(.18,.10,1.15),"a1774b")
        if stage:
            for z in [-.37,.32]:
                m.rod((x,.16,z),(x,.59,z),.024,.018,GREEN)
                for side in [-1,1]:
                    m.blob((x+side*.09,.36,z),(.14,.07,.08),"739650",6,3)
                m.add(tomato(),(x,.39,z),(.56,.56,.56))
    return m

def wagon(kind):
    m=Model()
    for x in [-.51,.51]:
        for z in [-.43,.44]:
            for i in range(12):
                a=TAU*i/12; b=TAU*(i+1)/12
                p=(x,.32+math.sin(a)*.30,z+math.cos(a)*.30)
                q=(x,.32+math.sin(b)*.30,z+math.cos(b)*.30)
                m.rod(p,q,.055,.055,BARK,5)
                if i%2==0: m.rod((x,.32,z),p,.023,.023,OAK,5)
            m.rod((x-.06,.32,z),(x+.06,.32,z),.075,.075,BRASS)
    m.box((0,.46,0),(.94,.11,1.33),WOOD)
    for x in [-.46,.46]:
        for y in [.56,.73]:
            m.box((x,y,0),(.07,.12,1.38),OAK)
        for z in [-.58,.58]: m.box((x,.66,z),(.09,.49,.09),WOOD)
    for z in [-.64,.64]: m.box((0,.65,z),(.91,.28,.07),OAK)
    for x in [-.31,.31]:
        m.rod((x,.42,.55),(x,.22,1.28),.035,.035,WOOD)
        for z in [-.4,0,.39]:
            if kind=="tomatoes": m.add(tomato(),(x,.66,z),(.94,.94,.94))
            elif kind=="basil": m.blob((x,.79,z),(.20,.19,.18),"688c46",7,4)
            else:
                m.rod((x,.54,z),(x,.87,z),.15,.145,CLAY)
                m.rod((x,.86,z),(x,.90,z),.15,.15,BRASS)
    return m

def house(kind):
    m=Model()
    roof="ab543a" if kind!="kitchen" else "547a78"
    m.box((0,.18,0),(3.25,.36,2.56),"a49c81")
    m.box((0,1.05,0),(3.08,1.51,2.40),"dfc797")
    for x in [-1.52,0,1.52]:
        m.box((x,1.04,1.21),(.13,1.64,.11),WOOD)
    for z in [-1.2,1.2]:
        m.tri((-1.54,1.8,z),(1.54,1.8,z),(0,2.91,z),"d8bd8d")
        m.tri((0,2.91,z),(1.54,1.8,z),(-1.54,1.8,z),"d8bd8d")
    # Slate courses overlap toward the eaves on both slopes.
    for side in [-1,1]:
        for row in range(5):
            for col in range(8):
                x0=side*(row*.35-.025); x1=side*((row+1)*.35+.02)
                y0=3.0-abs(x0)*.68; y1=3.0-abs(x1)*.68
                z0=-1.42+col*.357; z1=z0+.367
                pts=[(x0,y0,z0),(x0,y0,z1),(x1,y1,z1),(x1,y1,z0)]
                if side<0: pts.reverse()
                m.quad(*pts,shade(roof, .93+.035*((col*3+row)%5)))
        m.rod((side*1.77,1.80,-1.45),(side*1.77,1.80,1.45),.072,.072,BARK)
        m.rod((0,3.02,1.46),(side*1.78,1.8,1.46),.065,.065,WOOD)
    m.rod((0,3.02,-1.44),(0,3.02,1.44),.082,.082,roof)
    m.box((.82,2.7,-.54),(.36,1.1,.38),"a16f55")
    m.box((.82,3.25,-.54),(.45,.14,.46),"c8ae8a")
    m.box((-.68,.88,1.26),(.64,1.25,.12),BARK)
    m.box((-.67,.88,1.34),(.51,1.13,.065),"99643c")
    m.blob((-.48,.84,1.40),(.043,.043,.043),BRASS)
    for side in [-1,1]:
        x=.76 if side==1 else -1.54
        if side==1:
            m.box((x,1.19,1.25),(.78,.68,.09),"516d69")
            for dx in [-.45,.45]: m.box((x+dx,1.19,1.30),(.15,.79,.12),GREEN)
            m.box((x,1.19,1.33),(.04,.65,.04),IVORY)
            m.box((x,1.19,1.33),(.77,.045,.04),IVORY)
            m.box((x,.80,1.34),(.99,.1,.24),OAK)
        else:
            m.box((x,1.19,0),(.09,.65,.68),"637e79")
    m.box((-.66,.16,1.55),(.92,.20,.53),"b9ae92")
    if kind!="house":
        for x in [-2.7,-1.62]:
            m.rod((x,0,1.3),(x,1.45,1.3),.045,.042,WOOD)
        for i in range(7):
            m.box((-2.77+i*.2,1.43,1.05),(.201,.09,.92),IVORY if i%2 else (GREEN if kind=="garden" else CLAY))
        m.box((-2.18,.55,1.02),(1.39,.16,.63),OAK)
        for i in range(4):
            x=-2.62+i*.29
            if kind=="garden": m.add(tomato(),(x,.64,1.05),(.79,.79,.79))
            else:
                m.rod((x,.64,1.05),(x,.89,1.05),.11,.12,CLAY)
                m.rod((x,.89,1.05),(x,.95,1.05),.12,.12,BRASS)
        if kind=="garden":
            m.add(plot(1),(2.15,0,.55))
        else:
            m.blob((2.,.40,.5),(.60,.54,.51),"a26747",12,5)
            m.rod((2.,.79,.5),(2.,.9,.5),.40,.33,"bd8554")
    return m

def market_stall(stocked, festooned):
    m=Model()
    for x in [-1.34,1.34]:
        for z in [-.73,.73]:
            m.rod((x,0,z),(x,2.25,z),.075,.069,WOOD)
            m.box((x,.13,z),(.23,.26,.23),"a99b82")
    # Scalloped, striped canvas and the exposed timber ridge.
    for i in range(10):
        left=-1.60+i*.32; right=left+.322
        tone="447e73" if i%2==0 else "f4e3ba"
        for front in [-1,1]:
            edge=front*1.04
            points=[(left,2.56,0),(right,2.56,0),(right,2.12,edge),(left,2.12,edge)]
            if front==1: points.reverse()
            m.quad(*points,tone)
            m.box(((left+right)/2,2.04,edge),(.321,.18,.045),tone)
            m.blob(((left+right)/2,1.965,edge),(.161,.075,.026),tone,8,4)
    m.rod((-1.63,2.57,0),(1.63,2.57,0),.046,.046,OAK)
    for i in range(10):
        x=-1.23+i*.273
        m.box((x,.52,.70),(.265,.87,.09),shade(OAK,1.+.037*(i%3)))
    m.box((0,.94,.46),(2.93,.13,.91),WOOD)
    m.box((0,.99,.47),(3.00,.07,.95),OAK)
    m.box((0,.61,.77),(1.22,.47,.07),GREEN)
    for j in [-1,0,1]:
        x=j*.91
        m.box((x,1.04,.47),(.75,.11,.62),"a5794e")
        for z in [.14,.80]: m.box((x,1.16,z),(.82,.18,.045),IVORY)
        for side in [-1,1]: m.box((x+side*.39,1.16,.47),(.045,.18,.67),OAK)
        if stocked:
            for a in range(3):
                for b in range(2):
                    px=x+(a-1)*.23; pz=.32+b*.25
                    if j==-1: m.add(tomato(),(px,1.14,pz),(.68,.68,.68))
                    elif j==0: m.blob((px,1.28,pz),(.14,.20,.12),GREEN,7,4,a)
                    else:
                        m.rod((px,1.11,pz),(px,1.40,pz),.099,.098,CLAY)
                        m.rod((px,1.26,pz),(px,1.33,pz),.102,.102,IVORY)
                        m.rod((px,1.39,pz),(px,1.43,pz),.101,.101,BRASS)
    # A handcart, chalkboard and lantern make the market readable at farm scale.
    m.box((1.70,.57,.60),(.64,.99,.10),WOOD)
    m.box((1.70,.59,.665),(.51,.82,.05),"34594e")
    for y,width in [(.75,.35),(.65,.24),(.48,.30)]: m.box((1.70,y,.696),(width,.026,.015),IVORY)
    for x in [1.46,1.94]: m.rod((x,0,.49),(x,.94,.58),.035,.035,BARK)
    for x in [-1.36,1.36]:
        m.rod((x,1.68,.78),(x,1.94,.78),.018,.018,BARK)
        m.blob((x,1.62,.78),(.11,.15,.105),"e7ac58",8,5)
    if festooned:
        for x in [-1.6,1.6]:
            m.rod((x,0,.97),(x,2.98,.97),.039,.035,OAK)
        def cord(x):return 2.67+.27*(x/1.6)**2
        for i in range(10):
            x=-1.60+i*.32; end=x+.32
            m.rod((x,cord(x),.97),(end,cord(end),.97),.015,.015,IVORY,5)
            corners=[(x+.035,cord(x)-.02,.97),(x+.155,cord(x)-.27,.97),(end-.03,cord(end)-.02,.97)]
            col=[CLAY,"e5b354","658d7e"][i%3]
            m.tri(*corners,col); m.tri(*reversed(corners),col)
    return m

def world_models():
    models={"oak":tree(31),"orchard":tree(73),"fir":tree(55,True),"boulder":rock(8,True),"stone":rock(17,False),"tomato":tomato(),"farm-plot":plot(0),"planted":plot(1)}
    for name, stocked, festooned in [("market",False,False),("market-stocked",True,False),("market-fair",True,True)]:
        models[name]=market_stall(stocked,festooned)
    for k in ["axe","pickaxe","hoe"]: models[k]=tool(k)
    for k in ["house","garden","kitchen"]: models[k]=house(k)
    for k in ["tomatoes","basil","preserves"]: models["wagon-"+k]=wagon(k)
    m=Model()
    for x,y,z in [(-.22,.15,0),(.17,.15,.13),(0,.39,.09)]:
        m.rod((x,y,z-.54),(x+.05,y,z+.45),.16,.14,BARK)
        m.rod((x+.05,y,z+.44),(x+.05,y,z+.46),.13,.13,"d6b77e")
    models["wood"]=m
    m=Model();m.blob((0,.17,0),(.23,.23,.18),"ae8655",8,5);m.rod((0,.32,0),(0,.47,0),.058,.09,IVORY)
    m.add(tomato(),(0,.14,.135),(.4,.4,.4)); models["tomato-seeds"]=m
    # Meadow tiles are shared throughout the map. All grass sits below the picking plane tolerance.
    r=random.Random(741); m=Model()
    for _ in range(70):
        x,z=r.uniform(-5.9,5.9),r.uniform(-5.9,5.9)
        for j in range(3):
            off=r.uniform(-.10,.10); w=.027; h=r.uniform(.065,.19)
            m.tri((x+off-w,0,z),(x+off+w,0,z),(x+off+.05,h,z-.04),r.choice(["80984b","839b50","93a552"]))
        if r.random()<.14:
            m.blob((x,.15,z),(.055,.032,.055),r.choice(["f3da87","ebe3bc","cea6ab"]),6,3)
    models["meadow"]=m
    m=Model();n=48; span=140
    def vertex(i,j): return ((i/n-.5)*span,0,(j/n-.5)*span)
    for i in range(n):
        for j in range(n):
            col=shade("a3b87c",.98+.022*math.sin(i*.48+j*.39)+r.uniform(-.015,.015))
            m.quad(vertex(i,j),vertex(i,j+1),vertex(i+1,j+1),vertex(i+1,j),col)
    models["pasture"]=m
    m=Model()
    for i in range(80):
        a,b=i*TAU/80,(i+1)*TAU/80
        p=lambda r,t:(r*math.cos(t),0,r*math.sin(t))
        m.quad(p(.96,a),p(.96,b),p(1,b),p(1,a),"ffffff")
    models["ring"]=m
    return models
