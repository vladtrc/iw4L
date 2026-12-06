use super::catalog::{Builtin, Namespace::*, Owner::*, builtin_table};

pub(super) const IW4_CAMPAIGN_ONLY: &[Builtin] = builtin_table! {
    Function Script false => [
        "amplify",
        "amplifystop",
        "badplace_arc",
        "badplace_brush",
        "badplace_cylinder",
        "badplace_delete",
        "bulletspread",
        "bullettracer",
        "changelevel",
        "cinematic",
        "cinematicingame",
        "cinematicingameloop",
        "cinematicingameloopresident",
        "cinematicingamesync",
        "clearallcorpses",
        "clearlocalizedstrings",
        "commitsave",
        "commitwouldbevalid",
        "createthreatbiasgroup",
        "disableforcedsunshadows",
        "disableouterspacemodellighting",
        "drawcompassfriendlies",
        "enableforcednosunshadows",
        "enableforcedsunshadows",
        "enableouterspacemodellighting",
        "getaiarray",
        "getaicount",
        "getaispeciesarray",
        "getallnodes",
        "getallvehicletracksegments",
        "getcommandfromkey",
        "getcorpsearray",
        "getculldist",
        "getcycleoriginoffset",
    ];
    Function Script true => [
        "getdebugdvar",
        "getdebugdvarfloat",
        "getdebugdvarint",
    ];
    Function Script false => [
        "getfreeaicount",
        "getfxvisibility",
        "getkeybinding",
        "getmapsundirection",
        "getmapsunlight",
        "getnode",
        "getnodearray",
        "getnodesinradius",
        "getnodesinradiussorted",
    ];
    Function Script true => ["getreflectionlocs"];
    Function Script false => [
        "getspawnerarray",
        "getspawnerteamarray",
        "getstartangles",
        "getstartorigin",
        "getthreatbias",
        "gettimescale",
        "gettimesincelastpaused",
        "getvehicletracksegment",
        "getvehicletracksegmentarray",
        "getweaponclipmodel",
        "isai",
        "isarray",
        "iscinematicplaying",
        "isenemyteam",
        "isgodmode",
        "isnodeoccupied",
        "issaverecentlyloaded",
        "issavesuccessful",
        "issentient",
        "isturretactive",
        "lerpsundirection",
        "magicgrenade",
        "magicgrenademanual",
        "missionfailed",
        "missionsuccess",
        "notifyoncommand",
        "objective_additionalcurrent",
        "objective_additionalposition",
        "objective_current_nomessage",
        "objective_ring",
        "objective_setpointertextoverride",
        "objective_state_nomessage",
        "objective_string",
        "objective_string_nomessage",
        "precachenightvisioncodeassets",
        "refreshhudammocounter",
        "refreshhudcompass",
        "resetsundirection",
        "resetsunlight",
        "savegame",
        "savegamenocommit",
        "setblur",
        "setculldist",
    ];
    Function Script true => ["setdebugangles", "setdebugorigin"];
    Function Script false => [
        "sethalfresparticles",
        "setignoremegroup",
        "setnodepriority",
        "setphysicsgravitydir",
        "setsaveddvar",
        "setslowmotionview",
        "setsundirection",
        "setsunlight",
        "setthreatbias",
        "setthreatbiasagainstall",
        "settimescale",
        "setturretnode",
        "soundresettimescale",
        "soundsettimescalefactor",
        "stopcinematicingame",
        "target_clearreticlelockon",
        "target_getarray",
        "target_hidefromplayer",
        "target_isincircle",
        "target_isinrect",
        "target_istarget",
        "target_remove",
        "target_set",
        "target_setattackmode",
        "target_setjavelinonly",
        "target_setoffscreenshader",
        "target_setshader",
        "target_showtoplayer",
        "target_startreticlelockon",
        "threatbiasgroupexists",
        "unsetturretnode",
        "updategamerprofile",
        "updategamerprofileall",
        "weaponfightdist",
        "weaponmaxdist",
    ];
    Method Entity false => ["addaieventlistener"];
    Method Player false => ["allowcrouch"];
    Method Actor false => ["allowedstances"];
    Method Player false => [
        "allowfire",
        "allowlean",
        "allowmelee",
        "allowprone",
        "allowstand",
    ];
    Method Actor false => ["animcustom", "animmode"];
    Method Entity false => [
        "animrelative",
        "animscripted",
        "animscriptedthirdperson",
    ];
    Method Actor false => ["atdangerousnode"];
    Method Player false => ["buttonpressed"];
    Method Actor false => [
        "canattackenemynode",
        "cansee",
        "canshoot",
        "canshootenemy",
        "canuseturret",
    ];
    Method Entity false => ["castshadows"];
    Method Actor false => [
        "checkcoverexitposwithpath",
        "checkgrenadelaunch",
        "checkgrenadelaunchpos",
        "checkgrenadethrow",
        "checkgrenadethrowpos",
        "checkprone",
    ];
    Method Entity false => ["clearanim"];
    Method Actor false => [
        "clearenemy",
        "clearentitytarget",
        "clearfixednodesafevolume",
        "cleargoalvolume",
    ];
    Method Vehicle false => ["cleargoalyaw", "clearlookatent"];
    Method Actor false => ["clearpitchorient", "clearpotentialthreat"];
    Method Vehicle false => ["cleartargetyaw", "clearturrettarget"];
    Method Actor false => ["comparenodedirtopathdir"];
    Method Entity false => ["connectpaths"];
    Method Player false => [
        "deactivateeq",
        "disablebreaching",
        "disableinvulnerability",
        "disableturretdismount",
    ];
    Method Entity false => ["disconnectpaths"];
    Method Player false => ["dismountvehicle"];
    Method Entity false => [
        "dodamage",
        "doesnodeallowstance",
        "dontcastshadows",
        "dontinterpolate",
        "dospawn",
    ];
    Method Actor false => ["dropweapon"];
    Method Player false => [
        "enablebreaching",
        "enabledeathshield",
        "enablehealthshield",
        "enableinvulnerability",
        "enableturretdismount",
    ];
    Method Actor false => ["enterprone"];
    Method Entity false => ["eqoff", "eqon"];
    Method Actor false => [
        "exitprone",
        "findbestcovernode",
        "findcovernode",
        "findnearbycovernode",
        "findreacquiredirectpath",
        "findreacquireproximatepath",
        "findshufflecovernode",
        "firegrenadelauncher",
    ];
    Method Vehicle false => ["fireweapon"];
    Method Actor false => ["flagenemyunattackable", "forceteleport"];
    Method Player false => ["forceviewmodelanimation"];
    Method Sentient false => ["freeentitysentient"];
    Method Actor false => ["getanglestolikelyenemypath"];
    Method Entity true => ["getanimassettype"];
    Method Entity false => ["getanimtime", "getcentroid"];
    Method Sentient false => ["getclosestenemysqdist"];
    Method Actor false => ["getcovernode"];
    Method Entity true => ["getdebugeye"];
    Method Actor false => ["getdoorpathnode"];
    Method Sentient false => ["getdroptofloorposition"];
    Method Actor false => ["getenemyinfo"];
    Method Sentient false => ["getenemysqdist"];
    Method Entity true => ["getentnum"];
    Method Actor false => [
        "getfixednodesafevolume",
        "getgoalvolume",
        "getgroundenttype",
    ];
    Method Entity false => [
        "gethighestnodestance",
        "getlightcolor",
        "getlightexponent",
        "getlightfovinner",
        "getlightfovouter",
        "getlightradius",
    ];
    Method Actor false => [
        "getmotionangle",
        "getmuzzleangle",
        "getmuzzlepos",
        "getmuzzlesideoffsetpos",
        "getnegotiationendnode",
        "getnegotiationstartnode",
    ];
    Method Entity false => ["getplayerintelisfound", "getshootatpos"];
    Method Sentient false => ["getthreatbiasgroup"];
    Method Actor false => ["getturret"];
    Method Entity false => ["getvalidcoverpeekouts"];
    Method Player false => ["giveachievement"];
    Method Entity false => ["haseq"];
    Method Player false => ["hidehud"];
    Method Entity false => ["hideonclient"];
    Method Player false => ["hideviewmodel"];
    Method Actor false => ["invisiblenotsolid"];
    Method Sentient false => ["isbadguy"];
    Method Actor false => ["iscovervalidagainstenemy"];
    Method Player false => ["isfiring"];
    Method Actor false => ["isgrenadepossafe"];
    Method Sentient false => ["isindoor"];
    Method Actor false => [
        "isingoal",
        "isinscriptedstate",
        "isknownenemyinradius",
        "isknownenemyinvolume",
    ];
    Method Player false => ["islookingat", "ismeleeing"];
    Method Actor false => [
        "ismovesuppressed",
        "ispathdirect",
        "isstanceallowed",
        "issuppressed",
        "issuppressionwaiting",
    ];
    Method Player false => ["isthrowinggrenade"];
    Method Entity false => [
        "iswaitingonsound",
        "kill",
        "laserforceoff",
        "laserforceon",
        "laserhidefromclient",
    ];
    Method Actor false => ["lastknownpos", "lastknowntime"];
    Method Entity false => [
        "launch",
        "locklightvis",
        "magicgrenade",
        "magicgrenademanual",
    ];
    Method Sentient false => ["makeentitysentient"];
    Method Entity false => ["makefakeai"];
    Method Actor false => [
        "maymovefrompointtopoint",
        "maymovetopoint",
        "melee",
    ];
    Method Player false => ["mountvehicle"];
    Method Actor false => [
        "nearclaimnode",
        "nearclaimnodeandangle",
        "nearnode",
    ];
    Method Player false => ["nightvisionforceoff"];
    Method Actor false => ["orientmode"];
    Method Entity false => ["painvisionoff", "painvisionon"];
    Method Actor false => ["pickupgrenade"];
    Method Entity false => [
        "playerclearstreamorigin",
        "playersetgroundreferenceent",
        "playersetstreamorigin",
    ];
    Method Actor false => [
        "pushplayer",
        "reacquiremove",
        "reacquirestep",
    ];
    Method Entity false => ["removeaieventlistener"];
    Method Vehicle false => ["resumespeed", "returnplayercontrol"];
    Method Actor false => ["safeteleport", "seerecently"];
    Method Vehicle false => ["setairresistance"];
    Method Entity false => [
        "setanim",
        "setanimknob",
        "setanimknoball",
        "setanimknoballlimited",
        "setanimknoballlimitedrestart",
        "setanimknoballrestart",
        "setanimknoblimited",
        "setanimknoblimitedrestart",
        "setanimknobrestart",
        "setanimlimited",
        "setanimlimitedrestart",
        "setanimrestart",
        "setanimtime",
    ];
    Method Player false => ["setautopickup"];
    Method Entity false => ["setcorpseremovetimer"];
    Method Actor false => [
        "setdefaultaimlimits",
        "setengagementmaxdist",
        "setengagementmindist",
        "setentitytarget",
    ];
    Method Player false => [
        "seteq",
        "seteqbands",
        "seteqlerp",
    ];
    Method Actor false => ["setfixednodesafevolume"];
    Method Entity false => [
        "setflaggedanim",
        "setflaggedanimknob",
        "setflaggedanimknoball",
        "setflaggedanimknoballrestart",
        "setflaggedanimknoblimited",
        "setflaggedanimknoblimitedrestart",
        "setflaggedanimknobrestart",
        "setflaggedanimlimited",
        "setflaggedanimlimitedrestart",
        "setflaggedanimrestart",
    ];
    Method Actor false => ["setflashbanged"];
    Method Entity false => ["setfriendlychain"];
    Method Actor false => [
        "setgoalentity",
        "setgoalnode",
        "setgoalpos",
        "setgoalvolume",
        "setgoalvolumeauto",
    ];
    Method Vehicle false => ["setgoalyaw", "sethoverparams"];
    Method Entity false => [
        "setlightcolor",
        "setlightexponent",
        "setlightfovrange",
        "setlightradius",
    ];
    Method Actor false => ["setlookat", "setlookatanimnodes"];
    Method Vehicle false => ["setlookatent"];
    Method Actor false => ["setlookatentity"];
    Method Entity false => ["setlookattext"];
    Method Actor false => ["setlookatyawlimits"];
    Method Vehicle false => ["setmaxpitchroll", "setneargoalnotifydist"];
    Method Entity false => ["setplayerintelfound"];
    Method Actor false => [
        "setpotentialthreat",
        "setproneanimnodes",
        "setruntopos",
    ];
    Method Entity false => ["setsoundblend", "setspawnerteam"];
    Method Actor false => ["settalktospecies"];
    Method Vehicle false => ["settargetyaw"];
    Method Sentient false => ["setthreatbiasgroup"];
    Method Vehicle false => ["setturningability"];
    Method Actor false => ["setturretanim"];
    Method Entity false => ["setturretcanaidetach", "setturretignoregoals"];
    Method Vehicle false => [
        "setturrettargetent",
        "setturrettargetvec",
        "setvehgoalpos",
        "setvehicleteam",
        "setvehweapon",
        "setwaitnode",
        "setyawspeed",
    ];
    Method Actor false => [
        "shoot",
        "shootblank",
        "shouldfacemotion",
    ];
    Method Player false => ["showhud"];
    Method Entity false => ["showonclient"];
    Method Player false => ["showviewmodel"];
    Method Entity false => ["spawndrone", "stalingradspawn"];
    Method Actor false => ["startcoverarrival", "startcoverbehavior"];
    Method Entity false => ["startignoringspotlight", "startragdollfromimpact"];
    Method Actor false => ["startscriptedanim", "starttraversearrival"];
    Method Entity false => [
        "startusingheroonlylighting",
        "startusinglessfrequentlighting",
        "stopanimscripted",
        "stopignoringspotlight",
    ];
    Method Actor false => ["stoplookat"];
    Method Entity false => ["stopsoundchannel", "stopuseanimtree"];
    Method Actor false => ["stopuseturret"];
    Method Entity false => ["stopusingheroonlylighting", "stopusinglessfrequentlighting"];
    Method Actor false => [
        "teleport",
        "thermaldrawdisable",
        "thermaldrawenable",
        "throwgrenade",
        "traversemode",
        "trimpathtoattack",
    ];
    Method Entity false => ["unlocklightvis"];
    Method Actor false => ["updateplayersightaccuracy", "updateprone"];
    Method Player false => ["uploadscore", "uploadtime"];
    Method Entity false => ["useanimtree"];
    Method Actor false => ["usecovernode", "useturret"];
    Method Vehicle false => ["vehicle_getspeed", "vehicle_setspeed"];
    Method Player false => ["vehicleattackbuttonpressed"];
    Method Vehicle false => [
        "vehicleturretcontroloff",
        "vehicleturretcontrolon",
        "vehphys_starttrack",
    ];
    Method Actor false => ["visiblesolid", "withinapproxpathdist"];
};
