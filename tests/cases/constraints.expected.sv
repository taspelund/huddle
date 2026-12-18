class item extends uvm_sequence_item;
  rand bit [7:0] x, y;
  constraint legal_c {
    solve vtype before vl;
    x inside {[0:3], 5};
    soft y == 2;
    x dist {0 := 1, [1:5] :/ 4, default :/ 1};
    if (has_rd) {
      rd dist {RA := 5, T1 := 2, [SP:T0] :/ 1, [T2:T6] :/ 2};
      rd != rs1;
    } else if (x) y == 0;
    else {
      y < 3;
    }
    mode == FAST -> {
      y > 1;
      x < 2;
    }
    mode == SLOW -> y == 0;
    foreach (arr[i]) {
      arr[i] < 10;
    }
    unique {a, b, c};
    disable soft y;
  }
  constraint short_c {
    x < 10;
  }
  extern constraint ext_c;
  static constraint st_c {
    y != 0;
  }
endclass
constraint item::ext_c {
  x != 7;
}
module m;
  initial begin
    if (!std::randomize(name) with {
      name inside {instr_names};
    }) $fatal(1, "x");
    assert (
      req.randomize() with {
        addr == 0;
        len < 4;
      }
    );
    void'(this.randomize(a) with (a) {
      a > 0;
    });
  end
endmodule
