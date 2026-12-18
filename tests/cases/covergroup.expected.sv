covergroup valid_ready_cg(string name, string path) with function sample(bit valid, bit ready);
  option.per_instance = 1;
  option.name         = {path, "::", name};

  cp_valid_ready: coverpoint {valid, ready};
endgroup : valid_ready_cg

class c;
  covergroup cg @(posedge clk);
    type_option.weight = 0;
    cp_req_ack: coverpoint {req, ack} {
      ignore_bins ack_wo_req = {2'b01};
      bins vals[] = {[0:3], 5};
      wildcard bins odd = {4'b???1};
      bins rest = default;
      bins tr = (RESET => BOOT_SET), (1, 2 => 3[*2] => 4);
      illegal_bins big = cp with (item > 10) iff (en);
    }
    cp_hit_way: coverpoint way_num(tag_match_ic1) iff (lookup_valid_ic1 && tag_hit_ic1);
    data_req_cross: cross fill_req_ic0, cp_lookup_req iff (data_req_ic0) {
      bins no_err = binsof(err) intersect {0};
      illegal_bins x = !binsof(a) intersect {1}
          && (binsof(b) intersect {2} || binsof(c)) with (b > 1);
      function int f(int a);
        return a;
      endfunction
    }
    pmp_iside2_priv_bits_cross: cross cp_region_priv_bits, cp_req_type_iside2, cp_priv_lvl_iside2,
        pmp_iside2_req_err;
  endgroup
endclass
