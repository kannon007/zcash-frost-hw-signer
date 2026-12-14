// ============================================================================
// Zcash Shielded FROST 2-of-3 Air-Gapped QR Hardware Signer — 2-Piece Enclosure
// Parametric OpenSCAD CAD REV 1.1 (Single Source of Truth matching hardware/kicad PCB)
//
// EXTREME POSITIVE PCB TOLERANCE IRON LAW (NON-NEGOTIABLE):
//   - Nominal PCB:           56.00 x 108.00 x 1.60 mm (R = 2.50 mm)
//   - Extreme Positive PCB:  56.20 x 108.20 x 1.72 mm (+0.10 mm/edge, 1.72 mm Z)
//   - Inlay gap (per edge):  0.15 mm beyond extreme positive PCB (cavity 56.50 x 108.50 mm)
//   - Seam clearance:        0.04 mm radial lip-to-groove fit
//   - Axial PCB play:        0.06 mm at 1.72 mm PCB (strictly <= 0.08 mm, ZERO crush)
//   - H1/H2 Boss vs LCD:     +1.77 mm radial (+1.27 mm Y) clearance (ZERO collision)
//   - TAMP_IN1 SW6 HDT0001:  Solid molded boss @ Z=10.45 mm, guaranteed closed across
//                            1.48..1.72 mm PCB AND +/-0.15 mm MJF shell with ZERO crush
// ============================================================================

$fn = 48;

PART = "exploded"; // "assembled", "exploded", "bottom", "top", "buttons", "section_xz"

// --- Nominal & Extreme Positive PCB Dimensions (mm) ---
PCB_W_NOM      = 56.00;
PCB_H_NOM      = 108.00;
PCB_T_NOM      = 1.60;
PCB_R_NOM      = 2.50;

PCB_TOL_XY     = 0.10;   // +0.10 mm per edge (extreme positive)
PCB_T_MAX      = 1.72;   // 1.72 mm extreme positive FR-4 4-layer thickness

PCB_W_MAX      = PCB_W_NOM + 2 * PCB_TOL_XY; // 56.20 mm
PCB_H_MAX      = PCB_H_NOM + 2 * PCB_TOL_XY; // 108.20 mm

// --- Enclosure Tolerance Iron-Law Parameters (mm) ---
INLAY_GAP      = 0.15;   // Per-edge clearance beyond extreme positive PCB
SEAM_CLEARANCE = 0.04;   // Lip-to-groove radial clearance between Top & Bottom shells
AXIAL_PLAY_MAX = 0.06;   // At 1.72 mm PCB thickness (<= 0.08 mm required!)

CAVITY_W       = PCB_W_MAX + 2 * INLAY_GAP;  // 56.50 mm
CAVITY_H       = PCB_H_MAX + 2 * INLAY_GAP;  // 108.50 mm
CAVITY_R       = PCB_R_NOM + PCB_TOL_XY + INLAY_GAP; // 2.75 mm

WALL_T         = 2.25;
OUTER_W        = CAVITY_W + 2 * WALL_T;      // 61.00 mm
OUTER_H        = CAVITY_H + 2 * WALL_T;      // 113.00 mm
OUTER_R        = 5.00;

// --- Vertical Z-Stack Datums (Z=0 is Rear Exterior Face) ---
BACK_WALL_T    = 2.00;
CAM_WELL_Z     = 1.00;   // Recessed rear camera optical pocket floor (1.00 mm below inner floor)
FRONT_WALL_T   = 2.00;
Z_SHELF        = 6.20;   // Bottom shell PCB seating datum (4.20 mm rear component clear)
PCB_SLOT_Z     = PCB_T_MAX + AXIAL_PLAY_MAX; // 1.78 mm axial pocket
Z_CLAMP        = Z_SHELF + PCB_SLOT_Z;       // 7.98 mm Top shell PCB clamp rib datum
Z_SPLIT        = 8.00;   // Perimeter shell parting line
LIP_H          = 1.20;   // Light-tight stepped perimeter lip height
LIP_T          = 1.10;   // Stepped tongue radial thickness
TOTAL_Z        = 16.00;  // Exterior height (Top inner ceiling at Z = 14.00 mm)
Z_TOP_INNER    = TOTAL_Z - FRONT_WALL_T;     // 14.00 mm

// --- Feature Coordinates in Centered CAD Frame (X_cad = X_pcb - 28, Y_cad = 54 - Y_pcb) ---
MOUNT_POS = [[-23.5,  49.5], [ 23.5,  49.5], [-23.5, -49.5], [ 23.5, -49.5]];

LCD_CX = 0.0;   LCD_CY = 15.0;
LCD_OUTER_W = 42.72; LCD_OUTER_H = 60.26; // Y_cad: -15.13 .. +45.13 (+1.77 mm radial clear of H1/H2!)
LCD_VIEW_W  = 37.40; LCD_VIEW_H  = 49.60; // Active area 36.72 x 48.96 mm + 0.34 mm margin/side

CAM_CX = 0.0;   CAM_CY = 40.0;
CAM_APERTURE_D = 9.20;
CAM_CRADLE_W   = 8.80;

BTN_POS = [
    [  0.0, -22.0], // SW1 UP
    [  0.0, -39.0], // SW2 DOWN
    [-10.0, -30.5], // SW3 LEFT
    [ 10.0, -30.5], // SW4 RIGHT
    [  0.0, -30.5], // SW5 OK/CANCEL
];
BTN_HOLE_D     = 6.40;
BTN_CAP_D      = 6.00;

TAMP_CX = -19.0; TAMP_CY = -22.0; // SW6 C&K HDT0001 SPST-NO center
TAMP_BOSS_Z_TIP = 10.45;          // Solid molded boss tip (no elastomer needed; 1.05mm switch travel)

LED_POS = [[18.5, -22.0], [18.5, -28.0]]; // LED1 Green, LED2 Red

USB_CX = 0.0;
USB_Z_CENTER   = Z_SHELF + PCB_T_MAX + 1.58; // 9.50 mm
USB_SLOT_W     = 9.60;
USB_SLOT_H     = 3.80;
USB_BOOT_W     = 12.40;
USB_BOOT_H     = 6.40;
USB_BOOT_DEPTH = 1.80; // Cuts Y_cad = -56.50 .. -54.70 across BOTH Top and Bottom shells!

// --- Primitives ---
module rounded_rect_2d(w, h, r) {
    offset(r = r) square([w - 2 * r, h - 2 * r], center = true);
}

module rounded_box(w, h, z, r) {
    linear_extrude(height = z) rounded_rect_2d(w, h, r);
}

module pill_slot_y(w, h, y_start, y_end) {
    r = h / 2;
    depth = abs(y_end - y_start);
    yc = (y_start + y_end) / 2;
    translate([0, yc, 0])
        rotate([90, 0, 0])
            linear_extrude(height = depth, center = true)
                hull() {
                    translate([-(w/2 - r), 0]) circle(r = r);
                    translate([ (w/2 - r), 0]) circle(r = r);
                }
}

// --- Bottom Shell (Rear Camera Well + PCB Shelf + Stepped Perimeter Lip + USB-C Boot Relief) ---
module bottom_shell() {
    difference() {
        union() {
            rounded_box(OUTER_W, OUTER_H, Z_SPLIT, OUTER_R);
            // Stepped perimeter tongue lip Z = Z_SPLIT .. Z_SPLIT + LIP_H (9.20 mm)
            translate([0, 0, Z_SPLIT - 0.01])
                linear_extrude(height = LIP_H + 0.01)
                    difference() {
                        rounded_rect_2d(CAVITY_W + 2 * LIP_T, CAVITY_H + 2 * LIP_T, CAVITY_R + LIP_T);
                        rounded_rect_2d(CAVITY_W, CAVITY_H, CAVITY_R);
                    }
        }
        // Main internal PCB cavity (Z = BACK_WALL_T .. top of lip)
        translate([0, 0, BACK_WALL_T])
            rounded_box(CAVITY_W, CAVITY_H, Z_SPLIT + LIP_H + 1.0, CAVITY_R);

        // Recessed rear camera optical well (8.80 x 8.80 mm recessed down to CAM_WELL_Z = 1.00 mm)
        translate([CAM_CX - CAM_CRADLE_W / 2, CAM_CY - CAM_CRADLE_W / 2, CAM_WELL_Z])
            cube([CAM_CRADLE_W, CAM_CRADLE_W, BACK_WALL_T - CAM_WELL_Z + 0.2], center = false);

        // Rear camera lens window (Ø9.20 mm) + 45° anti-vignetting chamfer
        translate([CAM_CX, CAM_CY, -0.1])
            cylinder(d = CAM_APERTURE_D, h = CAM_WELL_Z + 0.5);
        translate([CAM_CX, CAM_CY, -0.05])
            cylinder(d1 = CAM_APERTURE_D + 1.8, d2 = CAM_APERTURE_D, h = 0.95);

        // USB-C through-slot & 1.80 mm deep recessed cable boot relief (spans BOTH shells!)
        translate([USB_CX, 0, USB_Z_CENTER]) {
            pill_slot_y(USB_SLOT_W, USB_SLOT_H, -OUTER_H / 2 - 0.5, -CAVITY_H / 2 + 0.5);
            pill_slot_y(USB_BOOT_W, USB_BOOT_H, -OUTER_H / 2 - 0.5, -OUTER_H / 2 + USB_BOOT_DEPTH);
        }

        // 4x M2.5 screw clearance holes + rear counterbores
        for (p = MOUNT_POS) {
            translate([p[0], p[1], -0.1])
                cylinder(d = 2.80, h = Z_SHELF + 1.0);
            translate([p[0], p[1], -0.1])
                cylinder(d = 5.20, h = 1.80);
        }
    }

    // Internal PCB Seating Standoffs (4 corners up to Z_SHELF = 6.20 mm)
    for (p = MOUNT_POS) {
        difference() {
            translate([p[0], p[1], BACK_WALL_T - 0.1])
                cylinder(d = 6.20, h = Z_SHELF - BACK_WALL_T + 0.1);
            translate([p[0], p[1], BACK_WALL_T - 0.2])
                cylinder(d = 2.80, h = Z_SHELF);
        }
    }

    // Perimeter PCB support shelf ribs along left/right inner walls
    for (sx = [-1, 1]) {
        for (ry = [-28, 0, 28]) {
            translate([sx * (CAVITY_W / 2 - 0.55) - 0.55, ry - 5.0, BACK_WALL_T])
                cube([1.10, 10.0, Z_SHELF - BACK_WALL_T], center = false);
        }
    }

    // Rear Camera Alignment Cradle walls above BACK_WALL_T (8.80 x 8.80 mm inner pocket)
    translate([CAM_CX, CAM_CY, BACK_WALL_T - 0.1])
        linear_extrude(height = 3.20)
            difference() {
                square([CAM_CRADLE_W + 2.4, CAM_CRADLE_W + 2.4], center = true);
                square([CAM_CRADLE_W, CAM_CRADLE_W], center = true);
            }
}

// --- Top Shell (Front 2.4" LCD Bezel + 5-Way Nav Holes + TAMP_IN1 Solid Boss + Groove Seal) ---
module top_shell() {
    groove_w = CAVITY_W + 2 * (LIP_T + SEAM_CLEARANCE); // 58.78 mm (+0.04 mm/side seam clearance)
    groove_h = CAVITY_H + 2 * (LIP_T + SEAM_CLEARANCE); // 110.78 mm
    groove_r = CAVITY_R + LIP_T + SEAM_CLEARANCE;

    difference() {
        translate([0, 0, Z_SPLIT])
            rounded_box(OUTER_W, OUTER_H, TOTAL_Z - Z_SPLIT, OUTER_R);

        translate([0, 0, Z_SPLIT - 0.1])
            rounded_box(CAVITY_W, CAVITY_H, Z_TOP_INNER - Z_SPLIT + 0.1, CAVITY_R);

        // Stepped perimeter groove accepting Bottom Shell tongue with 0.04 mm seam clearance
        translate([0, 0, Z_SPLIT - 0.05])
            rounded_box(groove_w, groove_h, LIP_H + 0.15, groove_r);

        // 2.4" ST7789 LCD Active Viewport Bezel Cutout + Front 45° Chamfer
        translate([LCD_CX - LCD_VIEW_W / 2, LCD_CY - LCD_VIEW_H / 2, Z_TOP_INNER - 0.2])
            cube([LCD_VIEW_W, LCD_VIEW_H, FRONT_WALL_T + 1.0], center = false);
        translate([LCD_CX, LCD_CY, TOTAL_Z - 0.90])
            hull() {
                linear_extrude(height = 0.05) square([LCD_VIEW_W, LCD_VIEW_H], center = true);
                translate([0, 0, 0.95])
                    linear_extrude(height = 0.05) square([LCD_VIEW_W + 1.8, LCD_VIEW_H + 1.8], center = true);
            }

        // 5-Way Navigation Button Through-Holes
        for (b = BTN_POS) {
            translate([b[0], b[1], Z_TOP_INNER - 0.2])
                cylinder(d = BTN_HOLE_D, h = FRONT_WALL_T + 1.0);
        }

        // Status LED Light-Pipe Bores (Green & Red)
        for (lp = LED_POS) {
            translate([lp[0], lp[1], Z_TOP_INNER - 0.2])
                cylinder(d = 2.00, h = FRONT_WALL_T + 1.0);
        }

        // Upper half of USB-C through-slot & 1.80 mm deep recessed cable boot relief (matches Bottom Shell!)
        translate([USB_CX, 0, USB_Z_CENTER]) {
            pill_slot_y(USB_SLOT_W, USB_SLOT_H, -OUTER_H / 2 - 0.5, -CAVITY_H / 2 + 0.5);
            pill_slot_y(USB_BOOT_W, USB_BOOT_H, -OUTER_H / 2 - 0.5, -OUTER_H / 2 + USB_BOOT_DEPTH);
        }
    }

    // 4x Top Heat-Set Insert Bosses (M2.5 brass insert Ø3.50 mm) clamping down to Z_CLAMP (7.98 mm)
    // H1/H2 clear 2.4" LCD outer module corners by +1.77 mm radial (+1.27 mm Y)!
    for (p = MOUNT_POS) {
        difference() {
            translate([p[0], p[1], Z_CLAMP])
                cylinder(d = 6.20, h = Z_TOP_INNER - Z_CLAMP + 0.1);
            translate([p[0], p[1], Z_CLAMP - 0.1])
                cylinder(d = 3.50, h = 4.60);
        }
    }

    // Internal TAMP_IN1 Solid Molded Boss for C&K HDT0001 (tip at Z = 10.45 mm)
    translate([TAMP_CX, TAMP_CY, TAMP_BOSS_Z_TIP])
        cylinder(d1 = 3.40, d2 = 4.80, h = Z_TOP_INNER - TAMP_BOSS_Z_TIP + 0.1);
}

// --- 5-Way Captured Tactile Button Plungers ---
module button_plungers() {
    z_stem_bot = Z_SHELF + PCB_T_MAX + 1.55; // 9.47 mm (+0.05 mm pre-travel above 1.72 mm PCB + 1.50 mm SW)
    for (b = BTN_POS) {
        translate([b[0], b[1], 0]) {
            translate([0, 0, Z_TOP_INNER - 1.20])
                cylinder(d = BTN_HOLE_D + 1.40, h = 1.00);
            translate([0, 0, Z_TOP_INNER - 1.20])
                cylinder(d = BTN_CAP_D, h = FRONT_WALL_T + 2.00);
            translate([0, 0, z_stem_bot])
                cylinder(d = 2.60, h = (Z_TOP_INNER - 1.20) - z_stem_bot + 0.1);
        }
    }
}

// --- Reference Extreme Positive Tolerance PCB Ghost (56.20 x 108.20 x 1.72 mm) ---
module pcb_extreme_positive() {
    color([0.05, 0.45, 0.25, 0.85])
        translate([0, 0, Z_SHELF])
            difference() {
                rounded_box(PCB_W_MAX, PCB_H_MAX, PCB_T_MAX, PCB_R_NOM + PCB_TOL_XY);
                for (p = MOUNT_POS)
                    translate([p[0], p[1], -0.1]) cylinder(d = 2.70, h = PCB_T_MAX + 0.2);
            }
}

if (PART == "bottom") {
    bottom_shell();
} else if (PART == "top") {
    top_shell();
} else if (PART == "buttons") {
    button_plungers();
} else if (PART == "assembled") {
    color([0.18, 0.20, 0.24]) bottom_shell();
    pcb_extreme_positive();
    color([0.25, 0.28, 0.34, 0.75]) top_shell();
    color([0.92, 0.68, 0.12]) button_plungers();
} else if (PART == "exploded") {
    color([0.18, 0.20, 0.24]) bottom_shell();
    translate([0, 0, 12]) pcb_extreme_positive();
    translate([0, 0, 26]) color([0.25, 0.28, 0.34]) top_shell();
    translate([0, 0, 38]) color([0.92, 0.68, 0.12]) button_plungers();
} else if (PART == "section_xz") {
    difference() {
        union() {
            color([0.18, 0.20, 0.24]) bottom_shell();
            pcb_extreme_positive();
            color([0.25, 0.28, 0.34]) top_shell();
            color([0.92, 0.68, 0.12]) button_plungers();
        }
        translate([-50, -60, -2]) cube([100, 60, 25]);
    }
}
