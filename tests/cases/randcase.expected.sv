module m;
  initial begin
    randcase
      1:                            init_sp(i);
      RV64D inside {supported_isa}: init_dp(i);
      3: begin
        x = 1;
      end
    endcase
  end
endmodule
